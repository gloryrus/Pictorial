#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod geometry;
mod i18n;
mod image_loader;
mod media;
mod prefs;
mod renderer;
mod ui;
mod video;
mod win_util;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Shell::DragAcceptFiles;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowExW, GetMessageW,
    LoadCursorW, LoadIconW, MessageBoxW, PostQuitMessage, RegisterClassExW, SendMessageTimeoutW,
    SetForegroundWindow, ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW, HWND_MESSAGE,
    IDC_ARROW, MB_ICONERROR, MB_OK, MSG, SMTO_ABORTIFHUNG, SW_RESTORE, WM_COPYDATA, WNDCLASSEXW,
    WS_EX_APPWINDOW, WS_EX_NOREDIRECTIONBITMAP, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU,
};

use crate::app::{DeferredAction, SharedAppContext, ViewerWindow, APP_NAME};
use crate::geometry::START_WINDOW_SIZE;
use crate::i18n::Language;
use crate::image_loader::AsyncImageLoader;
use crate::media::{is_supported_media, startup_files};
use crate::prefs::load_preferences;
use crate::renderer::SharedGraphics;
use crate::video::MediaFoundationGuard;
use crate::win_util::{
    configure_window_taskbar_identity, open_media_file_dialog, set_process_app_user_model_id,
};

const VIEWER_CLASS: PCWSTR = w!("PictorialWindowClass");
const IPC_HOST_CLASS: PCWSTR = w!("PictorialIpcHostClass");
const STARTUP_MUTEX_NAME: PCWSTR = w!("Local\\Pictorial_SingleInstance_Mutex_v1");
const IPC_OPEN_FILES_MAGIC: usize = 0x5049_4354; // "PICT"

struct AppHost {
    hinstance: HINSTANCE,
    ctx: Rc<SharedAppContext>,
    windows: HashMap<isize, Box<ViewerWindow>>,
    spawn_counter: usize,
    ipc_hwnd: HWND,
}

impl AppHost {
    fn open_files_or_empty(&mut self, files: Vec<PathBuf>) -> Result<(), String> {
        if files.is_empty() {
            // If an empty launcher window already exists, bring it to front; else open a new one.
            if let Some(empty_hwnd) = self
                .windows
                .values()
                .find(|w| w.is_empty())
                .map(|w| w.hwnd())
            {
                unsafe {
                    let _ = ShowWindow(empty_hwnd, SW_RESTORE);
                    let _ = SetForegroundWindow(empty_hwnd);
                }
                return Ok(());
            }
            self.spawn_window(None)?;
            return Ok(());
        }

        let mut iter = files.into_iter();
        if let Some(first) = iter.next() {
            // Reuse an existing empty window if present for the first file.
            let empty_key = self
                .windows
                .iter()
                .find(|(_, w)| w.is_empty())
                .map(|(&k, _)| k);
            if let Some(key) = empty_key {
                if let Some(win) = self.windows.get_mut(&key) {
                    win.open_path(&first);
                    let hwnd = win.hwnd();
                    unsafe {
                        let _ = ShowWindow(hwnd, SW_RESTORE);
                        let _ = SetForegroundWindow(hwnd);
                    }
                }
            } else {
                let hwnd = self.spawn_window(Some(first))?;
                unsafe {
                    let _ = SetForegroundWindow(hwnd);
                }
            }
        }

        for path in iter {
            let hwnd = self.spawn_window(Some(path))?;
            unsafe {
                let _ = SetForegroundWindow(hwnd);
            }
        }

        Ok(())
    }

    fn spawn_window(&mut self, initial_file: Option<PathBuf>) -> Result<HWND, String> {
        let wide_title: Vec<u16> = APP_NAME
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();

        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_APPWINDOW | WS_EX_NOREDIRECTIONBITMAP,
                VIEWER_CLASS,
                PCWSTR(wide_title.as_ptr()),
                WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX,
                100,
                100,
                START_WINDOW_SIZE as i32,
                START_WINDOW_SIZE as i32,
                None,
                None,
                Some(self.hinstance),
                None,
            )
            .map_err(|e| format!("CreateWindowExW failed: {e}"))?
        };

        unsafe {
            DragAcceptFiles(hwnd, true);
        }
        configure_window_taskbar_identity(hwnd);

        let cascade = self.spawn_counter;
        self.spawn_counter = self.spawn_counter.wrapping_add(1);

        let window = ViewerWindow::new(hwnd, Rc::clone(&self.ctx), initial_file, cascade)?;
        self.windows.insert(hwnd.0 as isize, Box::new(window));
        Ok(hwnd)
    }

    fn remove_window(&mut self, hwnd: HWND) {
        self.windows.remove(&(hwnd.0 as isize));
        self.ctx.graphics.commit();
        self.ctx.graphics.trim_memory();
        if self.windows.is_empty() {
            unsafe {
                if !self.ipc_hwnd.0.is_null() {
                    let _ = DestroyWindow(self.ipc_hwnd);
                }
                PostQuitMessage(0);
            }
        }
    }
}

thread_local! {
    static APP_HOST: RefCell<Option<AppHost>> = const { RefCell::new(None) };
}

unsafe extern "system" fn ipc_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_COPYDATA && lparam.0 != 0 {
        let cds = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
        if cds.dwData == IPC_OPEN_FILES_MAGIC {
            let paths = if !cds.lpData.is_null() && cds.cbData > 0 {
                let bytes = unsafe {
                    std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize)
                };
                String::from_utf8_lossy(bytes)
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .map(PathBuf::from)
                    .filter(|p| p.is_file() && is_supported_media(p))
                    .collect::<Vec<_>>()
            } else {
                Vec::new()
            };

            APP_HOST.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(host) = guard.as_mut() {
                        let _ = host.open_files_or_empty(paths);
                    }
                }
            });
            return LRESULT(1);
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

unsafe extern "system" fn viewer_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let mut handled: Option<(LRESULT, DeferredAction)> = None;
    APP_HOST.with(|cell| {
        if let Ok(mut guard) = cell.try_borrow_mut() {
            if let Some(host) = guard.as_mut() {
                if let Some(win) = host.windows.get_mut(&(hwnd.0 as isize)) {
                    handled = win.handle_message(msg, wparam, lparam);
                }
            }
        }
    });

    if let Some((res, deferred)) = handled {
        match deferred {
            DeferredAction::None => {}
            DeferredAction::CloseWindow => unsafe {
                let _ = DestroyWindow(hwnd);
            },
            DeferredAction::OpenFileDialog => {
                let started_strings = APP_HOST.with(|cell| {
                    let mut guard = cell.borrow_mut();
                    let host = guard.as_mut()?;
                    let strings = host.ctx.strings;
                    let win = host.windows.get_mut(&(hwnd.0 as isize))?;
                    if win.begin_open_dialog() {
                        Some(strings)
                    } else {
                        None
                    }
                });
                if let Some(strings) = started_strings {
                    let selected = open_media_file_dialog(hwnd, strings);
                    APP_HOST.with(|cell| {
                        if let Some(host) = cell.borrow_mut().as_mut() {
                            if let Some(win) = host.windows.get_mut(&(hwnd.0 as isize)) {
                                win.finish_open_dialog(selected);
                            }
                        }
                    });
                }
            }
            DeferredAction::OpenAdditionalFiles(extra) => {
                APP_HOST.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() {
                        if let Some(host) = guard.as_mut() {
                            let _ = host.open_files_or_empty(extra);
                        }
                    }
                });
            }
            DeferredAction::WindowDestroyed => {
                APP_HOST.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() {
                        if let Some(host) = guard.as_mut() {
                            host.remove_window(hwnd);
                        }
                    }
                });
            }
        }
        res
    } else {
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }
}

fn try_forward_to_existing_instance(files: &[PathBuf]) -> bool {
    unsafe {
        let Ok(existing) = FindWindowExW(Some(HWND_MESSAGE), None, IPC_HOST_CLASS, None) else {
            return false;
        };
        if existing.0.is_null() {
            return false;
        }

        let payload = files
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("\n");
        let bytes = payload.as_bytes();
        let cds = COPYDATASTRUCT {
            dwData: IPC_OPEN_FILES_MAGIC,
            cbData: bytes.len() as u32,
            lpData: if bytes.is_empty() {
                std::ptr::null_mut()
            } else {
                bytes.as_ptr() as *mut _
            },
        };

        let mut result = 0usize;
        let sent = SendMessageTimeoutW(
            existing,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(&cds as *const COPYDATASTRUCT as isize),
            SMTO_ABORTIFHUNG,
            5000,
            Some(&mut result),
        );
        sent.0 != 0
    }
}

fn show_fatal_error(msg: &str) {
    let wide_msg: Vec<u16> = msg.encode_utf16().chain(std::iter::once(0)).collect();
    let title = w!("Pictorial");
    unsafe {
        MessageBoxW(None, PCWSTR(wide_msg.as_ptr()), title, MB_OK | MB_ICONERROR);
    }
}

fn run() -> Result<(), String> {
    let initial_files = startup_files();

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(|e| format!("CoInitializeEx failed: {e}"))?;
    }
    set_process_app_user_model_id();

    struct ComGuard;
    impl Drop for ComGuard {
        fn drop(&mut self) {
            unsafe {
                CoUninitialize();
            }
        }
    }
    let _com_guard = ComGuard;
    let _mf_guard = MediaFoundationGuard::new();

    // Serialize single-instance check and IPC host creation so launching multiple files
    // from Windows Explorer simultaneously cleanly groups them in one Pictorial process.
    let mutex = unsafe { CreateMutexW(None, false, STARTUP_MUTEX_NAME).ok() };
    if let Some(h) = mutex {
        unsafe {
            let _ = WaitForSingleObject(h, 5000);
        }
    }

    if try_forward_to_existing_instance(&initial_files) {
        if let Some(h) = mutex {
            unsafe {
                let _ = ReleaseMutex(h);
                let _ = CloseHandle(h);
            }
        }
        return Ok(());
    }

    let hmodule = unsafe { GetModuleHandleW(None).map_err(|e| e.to_string())? };
    let hinstance: HINSTANCE = hmodule.into();

    let ipc_wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(ipc_wnd_proc),
        hInstance: hinstance,
        lpszClassName: IPC_HOST_CLASS,
        ..Default::default()
    };
    if unsafe { RegisterClassExW(&ipc_wc) } == 0 {
        if let Some(h) = mutex {
            unsafe {
                let _ = ReleaseMutex(h);
                let _ = CloseHandle(h);
            }
        }
        return Err("RegisterClassExW (IPC) failed".to_string());
    }

    let ipc_hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            IPC_HOST_CLASS,
            w!("Pictorial IPC"),
            Default::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(hinstance),
            None,
        )
        .map_err(|e| format!("CreateWindowExW (IPC) failed: {e}"))?
    };

    if let Some(h) = mutex {
        unsafe {
            let _ = ReleaseMutex(h);
            let _ = CloseHandle(h);
        }
    }

    let icon = unsafe { LoadIconW(Some(hinstance), PCWSTR(1 as *const u16)).ok() };
    let viewer_wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(viewer_wnd_proc),
        hInstance: hinstance,
        hIcon: icon.unwrap_or_default(),
        hIconSm: icon.unwrap_or_default(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() },
        lpszClassName: VIEWER_CLASS,
        ..Default::default()
    };
    if unsafe { RegisterClassExW(&viewer_wc) } == 0 {
        return Err("RegisterClassExW failed".to_string());
    }

    let strings = Language::detect().strings();
    let graphics = SharedGraphics::new(strings.locale)?;
    let image_loader = AsyncImageLoader::new();
    let prefs = RefCell::new(load_preferences());
    let ctx = Rc::new(SharedAppContext {
        graphics,
        image_loader,
        prefs,
        strings,
    });

    let mut host = AppHost {
        hinstance,
        ctx,
        windows: HashMap::new(),
        spawn_counter: 0,
        ipc_hwnd,
    };

    host.open_files_or_empty(initial_files)?;

    APP_HOST.with(|cell| {
        *cell.borrow_mut() = Some(host);
    });

    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    APP_HOST.with(|cell| {
        *cell.borrow_mut() = None;
    });

    Ok(())
}

fn main() {
    if let Err(err) = run() {
        show_fatal_error(&err);
        std::process::exit(1);
    }
}
