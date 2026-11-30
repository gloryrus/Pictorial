use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::core::{implement, Interface, BSTR, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, S_OK, WPARAM};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIFactory2, IDXGISwapChain1, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1,
    DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::Media::MediaFoundation::{
    CLSID_MFMediaEngineClassFactory, IMFAttributes, IMFDXGIDeviceManager, IMFMediaEngine,
    IMFMediaEngineClassFactory, IMFMediaEngineEx, IMFMediaEngineNotify, IMFMediaEngineNotify_Impl,
    MFCreateAttributes, MFCreateDXGIDeviceManager, MFCreateFile, MFShutdown, MFStartup, MFARGB,
    MFSTARTUP_FULL, MF_ACCESSMODE_READ, MF_FILEFLAGS_NONE, MF_MEDIA_ENGINE_CALLBACK,
    MF_MEDIA_ENGINE_DXGI_MANAGER, MF_MEDIA_ENGINE_PRELOAD_METADATA,
    MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, MF_OPENMODE_FAIL_IF_NOT_EXIST, MF_VERSION,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const WM_APP_VIDEO_EVENT: u32 = WM_APP + 2;

#[implement(IMFMediaEngineNotify)]
struct MediaEngineNotify {
    hwnd: isize,
    session_id: u32,
}

impl IMFMediaEngineNotify_Impl for MediaEngineNotify_Impl {
    fn EventNotify(&self, event: u32, _param1: usize, _param2: u32) -> windows::core::Result<()> {
        unsafe {
            let _ = PostMessageW(
                Some(HWND(self.hwnd as *mut _)),
                WM_APP_VIDEO_EVENT,
                WPARAM(event as usize),
                LPARAM(self.session_id as isize),
            );
        }
        Ok(())
    }
}

static MF_INITIALIZED: AtomicBool = AtomicBool::new(false);

pub fn ensure_mf_started() -> Result<(), String> {
    if !MF_INITIALIZED.load(Ordering::Acquire) {
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(|e| e.to_string())?;
        }
        MF_INITIALIZED.store(true, Ordering::Release);
    }
    Ok(())
}

pub struct MediaFoundationGuard;

impl MediaFoundationGuard {
    pub fn new() -> Self {
        Self
    }
}

impl Drop for MediaFoundationGuard {
    fn drop(&mut self) {
        if MF_INITIALIZED.swap(false, Ordering::AcqRel) {
            unsafe {
                let _ = MFShutdown();
            }
        }
    }
}

pub struct VideoPlayer {
    engine: IMFMediaEngine,
    session_id: u32,
    swap_chain: Option<IDXGISwapChain1>,
    video_w: u32,
    video_h: u32,
    has_frame: bool,
}

impl VideoPlayer {
    pub fn open(
        hwnd: HWND,
        d3d_device: &ID3D11Device,
        path: &Path,
        session_id: u32,
        playback_rate: f64,
        volume: f64,
    ) -> Result<Self, String> {
        ensure_mf_started()?;
        unsafe {
            let mut reset_token = 0u32;
            let mut dxgi_manager: Option<IMFDXGIDeviceManager> = None;
            MFCreateDXGIDeviceManager(&mut reset_token, &mut dxgi_manager)
                .map_err(|e| e.to_string())?;
            let dxgi_manager = dxgi_manager.ok_or("MFCreateDXGIDeviceManager returned None")?;
            dxgi_manager
                .ResetDevice(d3d_device, reset_token)
                .map_err(|e| e.to_string())?;

            let mut attrs: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut attrs, 4).map_err(|e| e.to_string())?;
            let attrs = attrs.ok_or("MFCreateAttributes returned None")?;

            let notify: IMFMediaEngineNotify = MediaEngineNotify {
                hwnd: hwnd.0 as isize,
                session_id,
            }
            .into();

            attrs
                .SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify)
                .map_err(|e| e.to_string())?;
            attrs
                .SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &dxgi_manager)
                .map_err(|e| e.to_string())?;
            attrs
                .SetUINT32(
                    &MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT,
                    DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32,
                )
                .map_err(|e| e.to_string())?;

            let factory: IMFMediaEngineClassFactory = CoCreateInstance(
                &CLSID_MFMediaEngineClassFactory,
                None,
                CLSCTX_INPROC_SERVER,
            )
            .map_err(|e| e.to_string())?;

            let engine = factory
                .CreateInstance(0, &attrs)
                .map_err(|e| e.to_string())?;

            let _ = engine.SetPreload(MF_MEDIA_ENGINE_PRELOAD_METADATA);
            let _ = engine.SetAutoPlay(true);
            let _ = engine.SetLoop(true);
            let _ = engine.SetVolume(volume.clamp(0.0, 1.0));
            let _ = engine.SetDefaultPlaybackRate(playback_rate);
            let _ = engine.SetPlaybackRate(playback_rate);

            // Prefer SetSourceFromByteStream so Unicode, '#', '%', '?' and UNC paths never fail.
            let loaded_via_stream = (|| -> Result<(), String> {
                let wide_path: Vec<u16> = path
                    .as_os_str()
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect();
                let stream = MFCreateFile(
                    MF_ACCESSMODE_READ,
                    MF_OPENMODE_FAIL_IF_NOT_EXIST,
                    MF_FILEFLAGS_NONE,
                    PCWSTR(wide_path.as_ptr()),
                )
                .map_err(|e| e.to_string())?;

                let engine_ex: IMFMediaEngineEx = engine.cast().map_err(|e| e.to_string())?;
                let hint = path_to_file_url(path);
                engine_ex
                    .SetSourceFromByteStream(&stream, &BSTR::from(hint))
                    .map_err(|e| e.to_string())
            })();

            if loaded_via_stream.is_err() {
                let url = path_to_file_url(path);
                engine
                    .SetSource(&BSTR::from(url))
                    .map_err(|e| e.to_string())?;
            }

            Ok(Self {
                engine,
                session_id,
                swap_chain: None,
                video_w: 0,
                video_h: 0,
                has_frame: false,
            })
        }
    }

    pub fn session_id(&self) -> u32 {
        self.session_id
    }

    pub fn native_size(&self) -> Option<(u32, u32)> {
        unsafe {
            let mut w = 0u32;
            let mut h = 0u32;
            if self.engine.GetNativeVideoSize(Some(&mut w), Some(&mut h)).is_ok()
                && w > 0
                && h > 0
            {
                Some((w, h))
            } else {
                None
            }
        }
    }

    pub fn duration(&self) -> f64 {
        unsafe {
            let d = self.engine.GetDuration();
            if d.is_finite() && d > 0.0 { d } else { 0.0 }
        }
    }

    pub fn current_time(&self) -> f64 {
        unsafe {
            let t = self.engine.GetCurrentTime();
            if t.is_finite() && t >= 0.0 { t } else { 0.0 }
        }
    }

    pub fn is_paused(&self) -> bool {
        unsafe { self.engine.IsPaused().as_bool() }
    }

    pub fn play(&self) {
        unsafe {
            let _ = self.engine.Play();
        }
    }

    pub fn pause(&self) {
        unsafe {
            let _ = self.engine.Pause();
        }
    }

    pub fn seek(&self, seconds: f64) {
        let dur = self.duration();
        let target = if dur > 0.0 {
            seconds.clamp(0.0, dur)
        } else {
            seconds.max(0.0)
        };
        unsafe {
            let _ = self.engine.SetCurrentTime(target);
        }
    }

    pub fn set_playback_rate(&self, rate: f64) {
        unsafe {
            let _ = self.engine.SetDefaultPlaybackRate(rate);
            let _ = self.engine.SetPlaybackRate(rate);
        }
    }

    pub fn set_volume(&self, volume: f64) {
        unsafe {
            let _ = self.engine.SetVolume(volume.clamp(0.0, 1.0));
        }
    }

    pub fn ensure_swap_chain(
        &mut self,
        d3d_device: &ID3D11Device,
        dxgi_factory: &IDXGIFactory2,
        w: u32,
        h: u32,
    ) -> Result<&IDXGISwapChain1, String> {
        let w = w.clamp(1, 8192);
        let h = h.clamp(1, 8192);
        if self.swap_chain.is_some() && self.video_w == w && self.video_h == h {
            return Ok(self.swap_chain.as_ref().unwrap());
        }

        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: w,
            Height: h,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: false.into(),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            Flags: 0,
        };

        let sc = unsafe {
            dxgi_factory
                .CreateSwapChainForComposition(d3d_device, &desc, None)
                .map_err(|e| e.to_string())?
        };
        self.video_w = w;
        self.video_h = h;
        self.swap_chain = Some(sc);
        self.has_frame = false;
        Ok(self.swap_chain.as_ref().unwrap())
    }

    pub fn swap_chain(&self) -> Option<&IDXGISwapChain1> {
        self.swap_chain.as_ref()
    }

    pub fn swap_chain_size(&self) -> (u32, u32) {
        (self.video_w, self.video_h)
    }

    /// Checks whether a new video frame is ready and transfers it directly to the DXGI swap chain.
    /// Returns `Ok(true)` if a frame was transferred and presented.
    pub fn tick_frame(&mut self, force: bool) -> Result<bool, String> {
        let Some(sc) = self.swap_chain.as_ref() else {
            return Ok(false);
        };

        unsafe {
            let mut pts = 0i64;
            let hr = (Interface::vtable(&self.engine).OnVideoStreamTick)(
                self.engine.as_raw(),
                &mut pts,
            );
            if hr != S_OK && !force {
                return Ok(false);
            }

            let back_buffer: ID3D11Texture2D = sc.GetBuffer(0).map_err(|e| e.to_string())?;
            let dst_rect = RECT {
                left: 0,
                top: 0,
                right: self.video_w as i32,
                bottom: self.video_h as i32,
            };
            let border = MFARGB {
                rgbBlue: 0,
                rgbGreen: 0,
                rgbRed: 0,
                rgbAlpha: 255,
            };

            if self
                .engine
                .TransferVideoFrame(&back_buffer, None, &dst_rect, Some(&border))
                .is_ok()
            {
                let _ = sc.Present(0, windows::Win32::Graphics::Dxgi::DXGI_PRESENT(0));
                self.has_frame = true;
                return Ok(true);
            }
        }

        Ok(false)
    }

    pub fn shutdown(&mut self) {
        unsafe {
            let _ = self.engine.Pause();
            let _ = self.engine.SetVolume(0.0);
            let _ = self.engine.Shutdown();
        }
        self.swap_chain = None;
    }
}

impl Drop for VideoPlayer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn path_to_file_url(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let mut encoded = String::with_capacity(raw.len() + 16);
    if let Some(unc) = raw.strip_prefix("//") {
        encoded.push_str("file://");
        percent_encode_path(&mut encoded, unc);
    } else {
        encoded.push_str("file:///");
        percent_encode_path(&mut encoded, raw.trim_start_matches('/'));
    }
    encoded
}

fn percent_encode_path(out: &mut String, s: &str) {
    for &b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b':' => {
                out.push(b as char);
            }
            _ => {
                use std::fmt::Write;
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
}
