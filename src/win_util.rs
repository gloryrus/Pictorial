use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use windows::core::{BOOL, GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, PROPERTYKEY, RECT};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, EnumDisplayMonitors,
    GetMonitorInfoW, MonitorFromPoint, SetWindowRgn, HDC, HMONITOR, MONITORINFOEXW,
    MONITOR_DEFAULTTONEAREST, RGN_OR,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{
    DragQueryFileW, FileOpenDialog, IFileOpenDialog, SetCurrentProcessExplicitAppUserModelID,
    FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, HDROP, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos,
    SetWindowTextW, GWL_EXSTYLE, GWL_STYLE, HWND_NOTOPMOST, HWND_TOPMOST, SM_CXSCREEN,
    SM_CYSCREEN, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE,
    SWP_NOZORDER, WS_BORDER, WS_CAPTION, WS_DLGFRAME, WS_EX_APPWINDOW, WS_EX_CLIENTEDGE,
    WS_EX_DLGMODALFRAME, WS_EX_WINDOWEDGE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_SYSMENU,
    WS_THICKFRAME,
};

use crate::geometry::Rect;
use crate::i18n::Strings;
use crate::media::{is_supported_media, IMAGE_EXTENSIONS, VIDEO_EXTENSIONS};
use crate::prefs::MonitorPreference;

const MONITORINFOF_PRIMARY: u32 = 1;

#[derive(Clone, Debug, PartialEq)]
pub struct MonitorInfo {
    pub device_name: String,
    pub work_area: Rect,
    pub monitor_rect: Rect,
    pub scale_factor: f32,
    pub is_primary: bool,
}

impl MonitorInfo {
    pub fn to_preference(&self) -> MonitorPreference {
        MonitorPreference {
            device_name: self.device_name.clone(),
            origin_x: self.work_area.x.round() as i32,
            origin_y: self.work_area.y.round() as i32,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct HitRegion {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub corner_radius: i32,
}

impl HitRegion {
    pub fn from_logical(rect: Rect, scale_factor: f32, corner_radius_logical: f32) -> Self {
        let sf = if scale_factor > 0.0 { scale_factor } else { 1.0 };
        let x = (rect.x * sf).floor() as i32;
        let y = (rect.y * sf).floor() as i32;
        let right = ((rect.x + rect.w) * sf).ceil() as i32;
        let bottom = ((rect.y + rect.h) * sf).ceil() as i32;
        Self {
            x,
            y,
            w: (right - x).max(1),
            h: (bottom - y).max(1),
            corner_radius: (corner_radius_logical * sf).round() as i32,
        }
    }
}

fn query_monitor_info(hmon: HMONITOR) -> Option<MonitorInfo> {
    unsafe {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if !GetMonitorInfoW(hmon, &mut info.monitorInfo).as_bool() {
            return None;
        }
        let work = info.monitorInfo.rcWork;
        let mon = info.monitorInfo.rcMonitor;
        let w = (work.right - work.left) as f32;
        let h = (work.bottom - work.top) as f32;
        if w <= 0.0 || h <= 0.0 {
            return None;
        }

        let len = info
            .szDevice
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(info.szDevice.len());
        let device_name = String::from_utf16_lossy(&info.szDevice[..len]);

        let mut dpi_x = 96u32;
        let mut dpi_y = 96u32;
        let scale_factor = if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y)
            .is_ok()
            && dpi_x >= 48
        {
            dpi_x as f32 / 96.0
        } else {
            1.0
        };

        Some(MonitorInfo {
            device_name,
            work_area: Rect::new(work.left as f32, work.top as f32, w, h),
            monitor_rect: Rect::new(
                mon.left as f32,
                mon.top as f32,
                (mon.right - mon.left) as f32,
                (mon.bottom - mon.top) as f32,
            ),
            scale_factor,
            is_primary: (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0,
        })
    }
}

pub fn enumerate_monitors() -> Vec<MonitorInfo> {
    unsafe extern "system" fn callback(
        hmon: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let list = unsafe { &mut *(data.0 as *mut Vec<MonitorInfo>) };
        if let Some(mon) = query_monitor_info(hmon) {
            list.push(mon);
        }
        BOOL(1)
    }

    let mut list = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(callback),
            LPARAM(&mut list as *mut Vec<MonitorInfo> as isize),
        );
    }

    if list.is_empty() {
        let (sw, sh) = unsafe {
            (
                GetSystemMetrics(SM_CXSCREEN).max(640) as f32,
                GetSystemMetrics(SM_CYSCREEN).max(480) as f32,
            )
        };
        list.push(MonitorInfo {
            device_name: r"\\.\DISPLAY1".to_string(),
            work_area: Rect::new(0.0, 0.0, sw, sh),
            monitor_rect: Rect::new(0.0, 0.0, sw, sh),
            scale_factor: 1.0,
            is_primary: true,
        });
    }
    list
}

pub fn monitor_at_screen_point(x: i32, y: i32) -> Option<MonitorInfo> {
    unsafe {
        let hmon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        if hmon.is_invalid() {
            return None;
        }
        query_monitor_info(hmon)
    }
}

pub fn cursor_screen_pos() -> Option<(i32, i32)> {
    unsafe {
        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_ok() {
            Some((pt.x, pt.y))
        } else {
            None
        }
    }
}

pub fn select_startup_monitor(
    monitors: &[MonitorInfo],
    preferred: Option<&MonitorPreference>,
    cursor: Option<(i32, i32)>,
) -> MonitorInfo {
    if let Some(pref) = preferred {
        if let Some(found) = monitors
            .iter()
            .find(|m| m.device_name.eq_ignore_ascii_case(&pref.device_name))
        {
            return found.clone();
        }
        // Fallback if Windows renumbered display IDs: match nearest origin within 200px.
        let mut best: Option<(&MonitorInfo, f32)> = None;
        for mon in monitors {
            let dx = mon.work_area.x - pref.origin_x as f32;
            let dy = mon.work_area.y - pref.origin_y as f32;
            let dist_sq = dx * dx + dy * dy;
            if dist_sq <= 200.0 * 200.0 && best.map_or(true, |(_, d)| dist_sq < d) {
                best = Some((mon, dist_sq));
            }
        }
        if let Some((found, _)) = best {
            return found.clone();
        }
    }

    if let Some((cx, cy)) = cursor {
        let pt = crate::geometry::Point::new(cx as f32, cy as f32);
        if let Some(found) = monitors.iter().find(|m| m.monitor_rect.contains(pt)) {
            return found.clone();
        }
    }

    monitors
        .iter()
        .find(|m| m.is_primary)
        .or_else(|| monitors.first())
        .cloned()
        .unwrap_or(MonitorInfo {
            device_name: r"\\.\DISPLAY1".to_string(),
            work_area: Rect::new(0.0, 0.0, 1280.0, 720.0),
            monitor_rect: Rect::new(0.0, 0.0, 1280.0, 720.0),
            scale_factor: 1.0,
            is_primary: true,
        })
}

pub fn set_process_app_user_model_id() {
    let id = to_wide_null("Farika.Pictorial");
    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(PCWSTR(id.as_ptr()));
    }
}

/// Explicitly sets the Windows Taskbar Jump List name ("Pictorial"), icon,
/// relaunch command, and AppUserModelID on the window so Windows never shows
/// stale MuiCache or older installed-shortcut descriptions in the taskbar menu.
pub fn configure_window_taskbar_identity(hwnd: HWND) {
    const PKEY_AUM_RELAUNCH_COMMAND: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0x9F4C2855_9F79_4B39_A8D0_E1D42DE1D5F3),
        pid: 2,
    };
    const PKEY_AUM_RELAUNCH_ICON: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0x9F4C2855_9F79_4B39_A8D0_E1D42DE1D5F3),
        pid: 3,
    };
    const PKEY_AUM_RELAUNCH_NAME: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0x9F4C2855_9F79_4B39_A8D0_E1D42DE1D5F3),
        pid: 4,
    };
    const PKEY_AUM_ID: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0x9F4C2855_9F79_4B39_A8D0_E1D42DE1D5F3),
        pid: 5,
    };

    unsafe {
        let Ok(store) = SHGetPropertyStoreForWindow::<IPropertyStore>(hwnd) else {
            return;
        };
        let app_id = PROPVARIANT::from("Farika.Pictorial");
        let display_name = PROPVARIANT::from("Pictorial");
        let _ = store.SetValue(&PKEY_AUM_ID, &app_id);
        let _ = store.SetValue(&PKEY_AUM_RELAUNCH_NAME, &display_name);

        if let Ok(exe) = std::env::current_exe() {
            let exe_str = exe.to_string_lossy();
            let cmd_str = format!("\"{exe_str}\"");
            let icon_str = format!("{exe_str},0");
            let cmd = PROPVARIANT::from(cmd_str.as_str());
            let icon = PROPVARIANT::from(icon_str.as_str());
            let _ = store.SetValue(&PKEY_AUM_RELAUNCH_COMMAND, &cmd);
            let _ = store.SetValue(&PKEY_AUM_RELAUNCH_ICON, &icon);
        }
        let _ = store.Commit();
    }
}

pub fn set_window_title(hwnd: HWND, title: &str) {
    let wide = to_wide_null(title);
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(wide.as_ptr()));
    }
}

pub fn clean_styles(hwnd: HWND) -> bool {
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let clean_style = (style
            & !(WS_CAPTION.0
                | WS_THICKFRAME.0
                | WS_BORDER.0
                | WS_DLGFRAME.0
                | WS_MAXIMIZEBOX.0))
            | WS_SYSMENU.0
            | WS_MINIMIZEBOX.0;
        let style_changed = style != clean_style;
        if style_changed {
            SetWindowLongPtrW(hwnd, GWL_STYLE, clean_style as isize);
        }

        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let clean_ex_style = (ex_style
            & !(WS_EX_DLGMODALFRAME.0 | WS_EX_CLIENTEDGE.0 | WS_EX_WINDOWEDGE.0))
            | WS_EX_APPWINDOW.0;
        let ex_style_changed = ex_style != clean_ex_style;
        if ex_style_changed {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, clean_ex_style as isize);
        }

        style_changed || ex_style_changed
    }
}

pub fn hide_dwm_border(hwnd: HWND) {
    const DWMWA_BORDER_COLOR: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(34);
    const DWMWA_COLOR_NONE: u32 = 0xFFFF_FFFE;
    let color = DWMWA_COLOR_NONE;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &color as *const u32 as *const _,
            std::mem::size_of::<u32>() as u32,
        );
    }
}

pub fn disable_window_border(hwnd: HWND) {
    if clean_styles(hwnd) {
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE
                    | SWP_NOSIZE
                    | SWP_NOZORDER
                    | SWP_NOOWNERZORDER
                    | SWP_NOACTIVATE
                    | SWP_FRAMECHANGED,
            );
        }
    }
    hide_dwm_border(hwnd);
}

pub fn set_window_topmost_clean(hwnd: HWND, topmost: bool) {
    let style_changed = clean_styles(hwnd);
    let insert_after = if topmost {
        HWND_TOPMOST
    } else {
        HWND_NOTOPMOST
    };
    let mut flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOOWNERZORDER | SWP_NOACTIVATE;
    if style_changed {
        flags |= SWP_FRAMECHANGED;
    }
    unsafe {
        let _ = SetWindowPos(hwnd, Some(insert_after), 0, 0, 0, 0, flags);
    }
    hide_dwm_border(hwnd);
}

pub fn set_window_bounds_clean(
    hwnd: HWND,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    topmost: bool,
) {
    let style_changed = clean_styles(hwnd);
    let insert_after = if topmost {
        HWND_TOPMOST
    } else {
        HWND_NOTOPMOST
    };
    let mut flags = SWP_NOOWNERZORDER | SWP_NOACTIVATE;
    if style_changed {
        flags |= SWP_FRAMECHANGED;
    }
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(insert_after),
            x,
            y,
            width.max(1),
            height.max(1),
            flags,
        );
    }
    hide_dwm_border(hwnd);
}

pub fn set_window_hit_regions(hwnd: HWND, regions: &[HitRegion]) {
    unsafe {
        if regions.is_empty() {
            SetWindowRgn(hwnd, None, true);
            return;
        }

        let combined = CreateRectRgn(0, 0, 0, 0);
        if combined.is_invalid() {
            return;
        }

        let mut added = 0usize;
        for r in regions.iter().filter(|r| r.w > 0 && r.h > 0) {
            let right = r.x.saturating_add(r.w);
            let bottom = r.y.saturating_add(r.h);
            let rgn = if r.corner_radius > 0 {
                let d = r.corner_radius.saturating_mul(2).saturating_sub(2).max(2);
                CreateRoundRectRgn(
                    r.x,
                    r.y,
                    right.saturating_add(1),
                    bottom.saturating_add(1),
                    d,
                    d,
                )
            } else {
                CreateRectRgn(r.x, r.y, right, bottom)
            };
            if rgn.is_invalid() {
                continue;
            }
            CombineRgn(Some(combined), Some(combined), Some(rgn), RGN_OR);
            let _ = DeleteObject(rgn.into());
            added += 1;
        }

        if added == 0 {
            let _ = DeleteObject(combined.into());
            SetWindowRgn(hwnd, None, true);
            return;
        }

        if SetWindowRgn(hwnd, Some(combined), true) == 0 {
            let _ = DeleteObject(combined.into());
        }
    }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn open_media_file_dialog(owner: HWND, strings: &Strings) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;

        let mut options = dialog.GetOptions().ok()?;
        options |= FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_FILEMUSTEXIST;
        let _ = dialog.SetOptions(options);

        let img_spec = IMAGE_EXTENSIONS
            .iter()
            .map(|e| format!("*.{e}"))
            .collect::<Vec<_>>()
            .join(";");
        let vid_spec = VIDEO_EXTENSIONS
            .iter()
            .map(|e| format!("*.{e}"))
            .collect::<Vec<_>>()
            .join(";");
        let all_spec = format!("{img_spec};{vid_spec}");

        let n_media = to_wide_null(strings.filter_media);
        let s_media = to_wide_null(&all_spec);
        let n_img = to_wide_null(strings.filter_images);
        let s_img = to_wide_null(&img_spec);
        let n_vid = to_wide_null(strings.filter_videos);
        let s_vid = to_wide_null(&vid_spec);

        let filters = [
            COMDLG_FILTERSPEC {
                pszName: PCWSTR(n_media.as_ptr()),
                pszSpec: PCWSTR(s_media.as_ptr()),
            },
            COMDLG_FILTERSPEC {
                pszName: PCWSTR(n_img.as_ptr()),
                pszSpec: PCWSTR(s_img.as_ptr()),
            },
            COMDLG_FILTERSPEC {
                pszName: PCWSTR(n_vid.as_ptr()),
                pszSpec: PCWSTR(s_vid.as_ptr()),
            },
        ];

        let _ = dialog.SetFileTypes(&filters);
        let _ = dialog.SetFileTypeIndex(1);

        if dialog.Show(Some(owner)).is_err() {
            return None;
        }

        let item = dialog.GetResult().ok()?;
        let pwstr: PWSTR = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let result = if !pwstr.0.is_null() {
            let mut len = 0usize;
            while *pwstr.0.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(pwstr.0, len);
            Some(PathBuf::from(OsString::from_wide(slice)))
        } else {
            None
        };
        CoTaskMemFree(Some(pwstr.0 as *const _));
        result
    }
}

pub fn extract_dropped_media_files(hdrop: HDROP) -> Vec<PathBuf> {
    let mut out = Vec::new();
    unsafe {
        let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
        for i in 0..count {
            let len = DragQueryFileW(hdrop, i, None);
            if len == 0 {
                continue;
            }
            let mut buf = vec![0u16; (len + 1) as usize];
            let written = DragQueryFileW(hdrop, i, Some(&mut buf));
            if written > 0 {
                let path = PathBuf::from(OsString::from_wide(&buf[..written as usize]));
                if path.is_file() && is_supported_media(&path) {
                    out.push(path);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_monitor_remembers_saved_device_and_falls_back() {
        let mon1 = MonitorInfo {
            device_name: r"\\.\DISPLAY1".to_string(),
            work_area: Rect::new(0.0, 0.0, 1920.0, 1040.0),
            monitor_rect: Rect::new(0.0, 0.0, 1920.0, 1080.0),
            scale_factor: 1.0,
            is_primary: true,
        };
        let mon2 = MonitorInfo {
            device_name: r"\\.\DISPLAY2".to_string(),
            work_area: Rect::new(1920.0, 0.0, 2560.0, 1400.0),
            monitor_rect: Rect::new(1920.0, 0.0, 2560.0, 1440.0),
            scale_factor: 1.5,
            is_primary: false,
        };
        let list = [mon1.clone(), mon2.clone()];

        let pref = mon2.to_preference();
        assert_eq!(select_startup_monitor(&list, Some(&pref), Some((100, 100))), mon2);

        // If saved monitor was disconnected, fall back to cursor monitor.
        let missing = MonitorPreference {
            device_name: r"\\.\DISPLAY9".to_string(),
            origin_x: -3000,
            origin_y: 0,
        };
        assert_eq!(
            select_startup_monitor(&list, Some(&missing), Some((2200, 300))),
            mon2
        );
    }
}
