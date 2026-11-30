use std::rc::Rc;

use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_COMPOSITE_MODE_SOURCE_OVER,
    D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D1_PIXEL_FORMAT, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap1, ID2D1Device, ID2D1DeviceContext, ID2D1Factory1,
    ID2D1SolidColorBrush, D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_PROPERTIES1,
    D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
    D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_0,
    D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11Multithread, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice2, IDCompositionDesktopDevice, IDCompositionSurface,
    IDCompositionTarget, IDCompositionVisual2, IDCompositionVisual3,
    DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteInlineObject, IDWriteTextFormat,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIAdapter, IDXGIDevice, IDXGIDevice3, IDXGIFactory2, IDXGISwapChain1,
};
use windows_numerics::{Matrix3x2, Vector2};

use crate::geometry::{Geometry, Rect, View};
use crate::ui::{
    ContextMenuLayout, HoverTarget, HudLayout, SpeedMenuLayout, CTX_MENU_RADIUS, HUD_RADIUS,
    OPEN_BUTTON_RADIUS, SPEED_POPUP_RADIUS,
};

const MAX_SURFACE_DIM: u32 = 4096;

#[inline]
pub(crate) fn color_rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

#[inline]
fn to_d2d_rect(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x,
        top: r.y,
        right: r.x + r.w,
        bottom: r.y + r.h,
    }
}

#[inline]
fn local_rect(r: Rect, origin: Rect) -> Rect {
    Rect::new(r.x - origin.x, r.y - origin.y, r.w, r.h)
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Process-wide GPU, Direct2D, DirectWrite, and DirectComposition resources
/// shared across all open viewer windows to minimize RAM and startup cost.
pub struct SharedGraphics {
    pub d3d_device: ID3D11Device,
    pub dxgi_device: IDXGIDevice,
    pub dxgi_factory: IDXGIFactory2,
    pub d2d_factory: ID2D1Factory1,
    pub d2d_context: ID2D1DeviceContext,
    pub dwrite_factory: IDWriteFactory,
    pub dcomp: IDCompositionDesktopDevice,

    pub fmt_open: IDWriteTextFormat,
    pub fmt_hud_title: IDWriteTextFormat,
    pub fmt_hud_small: IDWriteTextFormat,
    pub fmt_hud_small_center: IDWriteTextFormat,
    pub fmt_menu: IDWriteTextFormat,
    pub fmt_error: IDWriteTextFormat,
    _ellipsis_sign: Option<IDWriteInlineObject>,
}

impl SharedGraphics {
    pub fn new(locale: &str) -> Result<Rc<Self>, String> {
        unsafe {
            let feature_levels = [
                D3D_FEATURE_LEVEL_11_1,
                D3D_FEATURE_LEVEL_11_0,
                D3D_FEATURE_LEVEL_10_1,
                D3D_FEATURE_LEVEL_10_0,
            ];

            let mut d3d_device: Option<ID3D11Device> = None;
            let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;

            let hr = D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                windows::Win32::Foundation::HMODULE::default(),
                flags,
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut d3d_device),
                None,
                None,
            );
            if hr.is_err() {
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_WARP,
                    windows::Win32::Foundation::HMODULE::default(),
                    flags,
                    Some(&feature_levels),
                    D3D11_SDK_VERSION,
                    Some(&mut d3d_device),
                    None,
                    None,
                )
                .map_err(|e| format!("D3D11CreateDevice failed: {e}"))?;
            }
            let d3d_device = d3d_device.ok_or("D3D11 device is None")?;

            // Required for Media Foundation IMFMediaEngine DXGI worker threads.
            if let Ok(mt) = d3d_device.cast::<ID3D11Multithread>() {
                let _ = mt.SetMultithreadProtected(true);
            }

            let dxgi_device: IDXGIDevice = d3d_device.cast().map_err(|e| e.to_string())?;
            let adapter: IDXGIAdapter = dxgi_device.GetAdapter().map_err(|e| e.to_string())?;
            let dxgi_factory: IDXGIFactory2 =
                adapter.GetParent().map_err(|e| e.to_string())?;

            let d2d_factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                    .map_err(|e| format!("D2D1CreateFactory failed: {e}"))?;
            let d2d_device: ID2D1Device = d2d_factory
                .CreateDevice(&dxgi_device)
                .map_err(|e| format!("ID2D1Factory1::CreateDevice failed: {e}"))?;
            let d2d_context = d2d_device
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)
                .map_err(|e| format!("CreateDeviceContext failed: {e}"))?;

            let dwrite_factory: IDWriteFactory =
                DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                    .map_err(|e| format!("DWriteCreateFactory failed: {e}"))?;

            let d2d_unknown: windows_core::IUnknown =
                d2d_device.cast().map_err(|e| e.to_string())?;
            let dcomp: IDCompositionDesktopDevice =
                DCompositionCreateDevice2(Some(&d2d_unknown))
                    .map_err(|e| format!("DCompositionCreateDevice2 failed: {e}"))?;

            let fmt_open = create_text_format(
                &dwrite_factory,
                16.0,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                locale,
            )?;
            let fmt_hud_title = create_text_format(
                &dwrite_factory,
                13.0,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                locale,
            )?;
            let fmt_hud_small = create_text_format(
                &dwrite_factory,
                12.0,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                locale,
            )?;
            let fmt_hud_small_center = create_text_format(
                &dwrite_factory,
                12.0,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                locale,
            )?;
            let fmt_menu = create_text_format(
                &dwrite_factory,
                13.0,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                locale,
            )?;
            let fmt_error = create_text_format(
                &dwrite_factory,
                14.0,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                locale,
            )?;

            let ellipsis_sign = dwrite_factory
                .CreateEllipsisTrimmingSign(&fmt_hud_title)
                .ok();
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            let _ = fmt_hud_title.SetTrimming(&trimming, ellipsis_sign.as_ref());
            let _ = fmt_hud_title.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            let _ = fmt_menu.SetTrimming(&trimming, ellipsis_sign.as_ref());
            let _ = fmt_menu.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);

            Ok(Rc::new(Self {
                d3d_device,
                dxgi_device,
                dxgi_factory,
                d2d_factory,
                d2d_context,
                dwrite_factory,
                dcomp,
                fmt_open,
                fmt_hud_title,
                fmt_hud_small,
                fmt_hud_small_center,
                fmt_menu,
                fmt_error,
                _ellipsis_sign: ellipsis_sign,
            }))
        }
    }

    pub fn commit(&self) {
        unsafe {
            let _ = self.dcomp.Commit();
        }
    }

    /// Tells DXGI to release temporary staging/driver caches after closing a window or heavy media.
    pub fn trim_memory(&self) {
        unsafe {
            if let Ok(dxgi3) = self.dxgi_device.cast::<IDXGIDevice3>() {
                dxgi3.Trim();
            }
        }
    }
}

/// Lightweight per-window visual tree attached to `SharedGraphics`.
pub struct WindowRenderer {
    pub shared: Rc<SharedGraphics>,
    _target: IDCompositionTarget,
    _root_visual: IDCompositionVisual2,

    media_visual: IDCompositionVisual2,
    open_visual: IDCompositionVisual2,
    hud_visual: IDCompositionVisual3,
    speed_menu_visual: IDCompositionVisual2,
    ctx_menu_visual: IDCompositionVisual2,

    media_surface: Option<IDCompositionSurface>,
    media_surface_size: (u32, u32),
    source_bitmap: Option<ID2D1Bitmap1>,
    source_bitmap_size: (u32, u32),
    media_uses_swap_chain: bool,

    open_surface: Option<IDCompositionSurface>,
    open_surface_size: (u32, u32),

    hud_surface: Option<IDCompositionSurface>,
    hud_surface_size: (u32, u32),

    speed_surface: Option<IDCompositionSurface>,
    speed_surface_size: (u32, u32),

    ctx_surface: Option<IDCompositionSurface>,
    ctx_surface_size: (u32, u32),
}

impl WindowRenderer {
    pub fn new(hwnd: HWND, shared: Rc<SharedGraphics>) -> Result<Self, String> {
        unsafe {
            let target = shared
                .dcomp
                .CreateTargetForHwnd(hwnd, true)
                .map_err(|e| format!("CreateTargetForHwnd failed: {e}"))?;

            let root_visual = shared.dcomp.CreateVisual().map_err(|e| e.to_string())?;
            target.SetRoot(&root_visual).map_err(|e| e.to_string())?;

            let media_visual = shared.dcomp.CreateVisual().map_err(|e| e.to_string())?;
            let _ = media_visual
                .SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR);

            let open_visual = shared.dcomp.CreateVisual().map_err(|e| e.to_string())?;
            let hud_visual_base = shared.dcomp.CreateVisual().map_err(|e| e.to_string())?;
            let hud_visual: IDCompositionVisual3 =
                hud_visual_base.cast().map_err(|e| e.to_string())?;
            let _ = hud_visual.SetOpacity2(0.0);

            let speed_menu_visual = shared.dcomp.CreateVisual().map_err(|e| e.to_string())?;
            let ctx_menu_visual = shared.dcomp.CreateVisual().map_err(|e| e.to_string())?;

            root_visual
                .AddVisual(&media_visual, false, None)
                .map_err(|e| e.to_string())?;
            root_visual
                .AddVisual(&open_visual, false, None)
                .map_err(|e| e.to_string())?;
            root_visual
                .AddVisual(&hud_visual_base, false, None)
                .map_err(|e| e.to_string())?;
            root_visual
                .AddVisual(&speed_menu_visual, false, None)
                .map_err(|e| e.to_string())?;
            root_visual
                .AddVisual(&ctx_menu_visual, false, None)
                .map_err(|e| e.to_string())?;

            shared.commit();

            Ok(Self {
                shared,
                _target: target,
                _root_visual: root_visual,
                media_visual,
                open_visual,
                hud_visual,
                speed_menu_visual,
                ctx_menu_visual,
                media_surface: None,
                media_surface_size: (0, 0),
                source_bitmap: None,
                source_bitmap_size: (0, 0),
                media_uses_swap_chain: false,
                open_surface: None,
                open_surface_size: (0, 0),
                hud_surface: None,
                hud_surface_size: (0, 0),
                speed_surface: None,
                speed_surface_size: (0, 0),
                ctx_surface: None,
                ctx_surface_size: (0, 0),
            })
        }
    }

    pub fn commit(&self) {
        self.shared.commit();
    }

    pub fn clear_media(&mut self) {
        self.source_bitmap = None;
        self.source_bitmap_size = (0, 0);
        self.media_surface = None;
        self.media_surface_size = (0, 0);
        self.media_uses_swap_chain = false;
        unsafe {
            let _ = self.media_visual.SetContent(None);
        }
    }

    /// Drops the full-resolution source bitmap once not needed (e.g., when surface is already
    /// at full natural resolution or the window is pinned) to cut GPU/RAM usage in half.
    pub fn release_source_bitmap(&mut self) {
        self.source_bitmap = None;
        self.source_bitmap_size = (0, 0);
    }

    pub fn has_source_bitmap(&self) -> bool {
        self.source_bitmap.is_some()
    }

    pub fn upload_image_bitmap(
        &mut self,
        width: u32,
        height: u32,
        bgra: &[u8],
    ) -> Result<(), String> {
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
            ..Default::default()
        };

        let reuse = self.source_bitmap.is_some() && self.source_bitmap_size == (width, height);
        unsafe {
            if reuse {
                if let Some(bmp) = self.source_bitmap.as_ref() {
                    bmp.CopyFromMemory(None, bgra.as_ptr() as *const _, width * 4)
                        .map_err(|e| e.to_string())?;
                    return Ok(());
                }
            }
            let bmp = self
                .shared
                .d2d_context
                .CreateBitmap(
                    D2D_SIZE_U { width, height },
                    Some(bgra.as_ptr() as *const _),
                    width * 4,
                    &props,
                )
                .map_err(|e| e.to_string())?;
            self.source_bitmap = Some(bmp);
            self.source_bitmap_size = (width, height);
            self.media_uses_swap_chain = false;
        }
        Ok(())
    }

    pub fn media_surface_size(&self) -> (u32, u32) {
        self.media_surface_size
    }

    pub fn render_bitmap_to_media_surface(
        &mut self,
        target_w: u32,
        target_h: u32,
        keep_source_for_zoom: bool,
    ) -> Result<(), String> {
        let Some(bmp) = self.source_bitmap.as_ref() else {
            return Ok(());
        };
        let (src_w, src_h) = self.source_bitmap_size;
        let w = target_w.clamp(1, MAX_SURFACE_DIM);
        let h = target_h.clamp(1, MAX_SURFACE_DIM);

        unsafe {
            if self.media_surface.is_none()
                || self.media_surface_size != (w, h)
                || self.media_uses_swap_chain
            {
                let surface = self
                    .shared
                    .dcomp
                    .CreateSurface(
                        w,
                        h,
                        DXGI_FORMAT_B8G8R8A8_UNORM,
                        DXGI_ALPHA_MODE_PREMULTIPLIED,
                    )
                    .map_err(|e| e.to_string())?;
                self.media_visual
                    .SetContent(&surface)
                    .map_err(|e| e.to_string())?;
                self.media_surface = Some(surface);
                self.media_surface_size = (w, h);
                self.media_uses_swap_chain = false;
            }

            let surface = self.media_surface.as_ref().unwrap();
            let mut offset = POINT::default();
            let dc: ID2D1DeviceContext = surface
                .BeginDraw(None, &mut offset)
                .map_err(|e| e.to_string())?;

            dc.SetDpi(96.0, 96.0);
            let sx = w as f32 / src_w.max(1) as f32;
            let sy = h as f32 / src_h.max(1) as f32;
            dc.SetTransform(&Matrix3x2 {
                M11: sx,
                M12: 0.0,
                M21: 0.0,
                M22: sy,
                M31: offset.x as f32,
                M32: offset.y as f32,
            });
            dc.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));
            dc.DrawImage(
                bmp,
                None,
                None,
                D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                D2D1_COMPOSITE_MODE_SOURCE_OVER,
            );
            surface.EndDraw().map_err(|e| e.to_string())?;
        }

        // If the rendered surface already holds full natural resolution (or caller doesn't
        // need the extra copy), immediately drop `source_bitmap` to halve image memory.
        if !keep_source_for_zoom || (w >= src_w && h >= src_h) {
            self.release_source_bitmap();
        }
        Ok(())
    }

    pub fn attach_video_swap_chain(
        &mut self,
        sc: &IDXGISwapChain1,
        w: u32,
        h: u32,
    ) -> Result<(), String> {
        self.source_bitmap = None;
        self.source_bitmap_size = (0, 0);
        self.media_surface = None;
        self.media_surface_size = (w.max(1), h.max(1));
        self.media_uses_swap_chain = true;
        unsafe {
            self.media_visual
                .SetContent(sc)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn render_video_error(
        &mut self,
        message: &str,
        w: u32,
        h: u32,
        sf: f32,
    ) -> Result<(), String> {
        let phys_w = ((w as f32 * sf).round() as u32).clamp(240, 1280);
        let phys_h = ((h as f32 * sf).round() as u32).clamp(120, 720);
        self.source_bitmap = None;
        self.source_bitmap_size = (0, 0);
        self.media_uses_swap_chain = false;

        unsafe {
            let surface = self
                .shared
                .dcomp
                .CreateSurface(
                    phys_w,
                    phys_h,
                    DXGI_FORMAT_B8G8R8A8_UNORM,
                    DXGI_ALPHA_MODE_PREMULTIPLIED,
                )
                .map_err(|e| e.to_string())?;
            self.media_visual
                .SetContent(&surface)
                .map_err(|e| e.to_string())?;
            self.media_surface = Some(surface);
            self.media_surface_size = (phys_w, phys_h);

            let surface = self.media_surface.as_ref().unwrap();
            let mut offset = POINT::default();
            let dc: ID2D1DeviceContext = surface
                .BeginDraw(None, &mut offset)
                .map_err(|e| e.to_string())?;
            dc.SetDpi(96.0, 96.0);
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            dc.SetTransform(&Matrix3x2 {
                M11: sf,
                M12: 0.0,
                M21: 0.0,
                M22: sf,
                M31: offset.x as f32,
                M32: offset.y as f32,
            });
            dc.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            let lw = phys_w as f32 / sf;
            let lh = phys_h as f32 / sf;
            let bg = dc
                .CreateSolidColorBrush(&color_rgba(20, 20, 24, 0.92), None)
                .map_err(|e| e.to_string())?;
            let border = dc
                .CreateSolidColorBrush(&color_rgba(68, 68, 76, 1.0), None)
                .map_err(|e| e.to_string())?;
            let text_brush = dc
                .CreateSolidColorBrush(&color_rgba(235, 235, 240, 1.0), None)
                .map_err(|e| e.to_string())?;

            let rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: 1.0,
                    top: 1.0,
                    right: lw - 1.0,
                    bottom: lh - 1.0,
                },
                radiusX: 12.0,
                radiusY: 12.0,
            };
            dc.FillRoundedRectangle(&rr, &bg);
            dc.DrawRoundedRectangle(&rr, &border, 1.0, None);

            draw_text(
                &self.shared.dwrite_factory,
                &dc,
                &self.shared.fmt_error,
                &text_brush,
                message,
                Rect::new(16.0, 16.0, (lw - 32.0).max(20.0), (lh - 32.0).max(20.0)),
                false,
            );
            surface.EndDraw().map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn update_media_transform(
        &self,
        geometry: Geometry,
        view: View,
        rotation: u16,
        sf: f32,
    ) {
        let (surf_w, surf_h) = self.media_surface_size;
        if surf_w == 0 || surf_h == 0 {
            return;
        }
        let sw = surf_w as f32;
        let sh = surf_h as f32;

        let target_w = (geometry.image.w * view.scale * sf).max(1.0);
        let target_h = (geometry.image.h * view.scale * sf).max(1.0);
        let sx = target_w / sw;
        let sy = target_h / sh;

        let (cos_a, sin_a) = match rotation % 360 {
            90 => (0.0f32, 1.0f32),
            180 => (-1.0f32, 0.0f32),
            270 => (0.0f32, -1.0f32),
            _ => (1.0f32, 0.0f32),
        };

        let m11 = sx * cos_a;
        let m12 = sx * sin_a;
        let m21 = -sy * sin_a;
        let m22 = sy * cos_a;
        let cx = view.center.x * sf;
        let cy = view.center.y * sf;
        let m31 = cx - (sw * 0.5) * m11 - (sh * 0.5) * m21;
        let m32 = cy - (sw * 0.5) * m12 - (sh * 0.5) * m22;

        let matrix = Matrix3x2 {
            M11: m11,
            M12: m12,
            M21: m21,
            M22: m22,
            M31: m31,
            M32: m32,
        };

        unsafe {
            let _ = self.media_visual.SetTransform2(&matrix);
        }
    }

    pub fn hide_open_button(&mut self) {
        self.open_surface = None;
        self.open_surface_size = (0, 0);
        unsafe {
            let _ = self.open_visual.SetContent(None);
        }
    }

    pub fn render_open_button(
        &mut self,
        rect: Rect,
        hovered: bool,
        label: &str,
        sf: f32,
    ) -> Result<(), String> {
        let phys_w = ((rect.w * sf).ceil() as u32).max(1);
        let phys_h = ((rect.h * sf).ceil() as u32).max(1);

        unsafe {
            if self.open_surface.is_none() || self.open_surface_size != (phys_w, phys_h) {
                let surface = self
                    .shared
                    .dcomp
                    .CreateSurface(
                        phys_w,
                        phys_h,
                        DXGI_FORMAT_B8G8R8A8_UNORM,
                        DXGI_ALPHA_MODE_PREMULTIPLIED,
                    )
                    .map_err(|e| e.to_string())?;
                self.open_visual
                    .SetContent(&surface)
                    .map_err(|e| e.to_string())?;
                self.open_surface = Some(surface);
                self.open_surface_size = (phys_w, phys_h);
            }

            let matrix = Matrix3x2::translation((rect.x * sf).round(), (rect.y * sf).round());
            let _ = self.open_visual.SetTransform2(&matrix);

            let surface = self.open_surface.as_ref().unwrap();
            let mut offset = POINT::default();
            let dc: ID2D1DeviceContext = surface
                .BeginDraw(None, &mut offset)
                .map_err(|e| e.to_string())?;
            dc.SetDpi(96.0, 96.0);
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            dc.SetTransform(&Matrix3x2 {
                M11: sf,
                M12: 0.0,
                M21: 0.0,
                M22: sf,
                M31: offset.x as f32,
                M32: offset.y as f32,
            });
            dc.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            let bg_color = if hovered {
                color_rgba(38, 38, 44, 0.98)
            } else {
                color_rgba(26, 26, 30, 0.96)
            };
            let bg = dc
                .CreateSolidColorBrush(&bg_color, None)
                .map_err(|e| e.to_string())?;
            let border = dc
                .CreateSolidColorBrush(&color_rgba(51, 51, 56, 1.0), None)
                .map_err(|e| e.to_string())?;
            let fg = dc
                .CreateSolidColorBrush(&color_rgba(238, 238, 238, 1.0), None)
                .map_err(|e| e.to_string())?;

            let rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: 0.5,
                    top: 0.5,
                    right: rect.w - 0.5,
                    bottom: rect.h - 0.5,
                },
                radiusX: OPEN_BUTTON_RADIUS,
                radiusY: OPEN_BUTTON_RADIUS,
            };
            dc.FillRoundedRectangle(&rr, &bg);
            dc.DrawRoundedRectangle(&rr, &border, 1.0, None);

            draw_text(
                &self.shared.dwrite_factory,
                &dc,
                &self.shared.fmt_open,
                &fg,
                label,
                Rect::new(0.0, 0.0, rect.w, rect.h),
                false,
            );

            surface.EndDraw().map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn set_hud_opacity(&self, opacity: f32) {
        unsafe {
            let _ = self.hud_visual.SetOpacity2(opacity.clamp(0.0, 1.0));
        }
    }

    pub fn hide_hud(&mut self) {
        self.set_hud_opacity(0.0);
        self.hud_surface = None;
        self.hud_surface_size = (0, 0);
        unsafe {
            let _ = self.hud_visual.SetContent(None);
        }
    }

    pub fn update_hud_position(&self, bounds: Rect, sf: f32) {
        let matrix = Matrix3x2::translation((bounds.x * sf).round(), (bounds.y * sf).round());
        unsafe {
            let visual2: IDCompositionVisual2 = self.hud_visual.cast().unwrap();
            let _ = visual2.SetTransform2(&matrix);
        }
    }

    pub fn render_hud(
        &mut self,
        hud: &HudLayout,
        video_paused: bool,
        hover: HoverTarget,
        opacity: f32,
        sf: f32,
    ) -> Result<(), String> {
        let phys_w = ((hud.bounds.w * sf).ceil() as u32).max(1);
        let phys_h = ((hud.bounds.h * sf).ceil() as u32).max(1);

        unsafe {
            if self.hud_surface.is_none() || self.hud_surface_size != (phys_w, phys_h) {
                let surface = self
                    .shared
                    .dcomp
                    .CreateSurface(
                        phys_w,
                        phys_h,
                        DXGI_FORMAT_B8G8R8A8_UNORM,
                        DXGI_ALPHA_MODE_PREMULTIPLIED,
                    )
                    .map_err(|e| e.to_string())?;
                self.hud_visual
                    .SetContent(&surface)
                    .map_err(|e| e.to_string())?;
                self.hud_surface = Some(surface);
                self.hud_surface_size = (phys_w, phys_h);
            }

            self.update_hud_position(hud.bounds, sf);
            self.set_hud_opacity(opacity);

            let surface = self.hud_surface.as_ref().unwrap();
            let mut offset = POINT::default();
            let dc: ID2D1DeviceContext = surface
                .BeginDraw(None, &mut offset)
                .map_err(|e| e.to_string())?;
            dc.SetDpi(96.0, 96.0);
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            dc.SetTransform(&Matrix3x2 {
                M11: sf,
                M12: 0.0,
                M21: 0.0,
                M22: sf,
                M31: offset.x as f32,
                M32: offset.y as f32,
            });
            dc.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            paint_hud_contents(&self.shared, &dc, hud, video_paused, hover)?;

            surface.EndDraw().map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn hide_speed_menu(&mut self) {
        self.speed_surface = None;
        self.speed_surface_size = (0, 0);
        unsafe {
            let _ = self.speed_menu_visual.SetContent(None);
        }
    }

    pub fn render_speed_menu(
        &mut self,
        menu: &SpeedMenuLayout,
        active_rate: f64,
        hover: HoverTarget,
        sf: f32,
    ) -> Result<(), String> {
        let phys_w = ((menu.bounds.w * sf).ceil() as u32).max(1);
        let phys_h = ((menu.bounds.h * sf).ceil() as u32).max(1);

        unsafe {
            if self.speed_surface.is_none() || self.speed_surface_size != (phys_w, phys_h) {
                let surface = self
                    .shared
                    .dcomp
                    .CreateSurface(
                        phys_w,
                        phys_h,
                        DXGI_FORMAT_B8G8R8A8_UNORM,
                        DXGI_ALPHA_MODE_PREMULTIPLIED,
                    )
                    .map_err(|e| e.to_string())?;
                self.speed_menu_visual
                    .SetContent(&surface)
                    .map_err(|e| e.to_string())?;
                self.speed_surface = Some(surface);
                self.speed_surface_size = (phys_w, phys_h);
            }

            let matrix = Matrix3x2::translation(
                (menu.bounds.x * sf).round(),
                (menu.bounds.y * sf).round(),
            );
            let _ = self.speed_menu_visual.SetTransform2(&matrix);

            let surface = self.speed_surface.as_ref().unwrap();
            let mut offset = POINT::default();
            let dc: ID2D1DeviceContext = surface
                .BeginDraw(None, &mut offset)
                .map_err(|e| e.to_string())?;
            dc.SetDpi(96.0, 96.0);
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            dc.SetTransform(&Matrix3x2 {
                M11: sf,
                M12: 0.0,
                M21: 0.0,
                M22: sf,
                M31: offset.x as f32,
                M32: offset.y as f32,
            });
            dc.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            paint_speed_menu_contents(&self.shared, &dc, menu, active_rate, hover)?;

            surface.EndDraw().map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn hide_context_menu(&mut self) {
        self.ctx_surface = None;
        self.ctx_surface_size = (0, 0);
        unsafe {
            let _ = self.ctx_menu_visual.SetContent(None);
        }
    }

    pub fn render_context_menu(
        &mut self,
        menu: &ContextMenuLayout,
        hover: HoverTarget,
        sf: f32,
    ) -> Result<(), String> {
        let phys_w = ((menu.bounds.w * sf).ceil() as u32).max(1);
        let phys_h = ((menu.bounds.h * sf).ceil() as u32).max(1);

        unsafe {
            if self.ctx_surface.is_none() || self.ctx_surface_size != (phys_w, phys_h) {
                let surface = self
                    .shared
                    .dcomp
                    .CreateSurface(
                        phys_w,
                        phys_h,
                        DXGI_FORMAT_B8G8R8A8_UNORM,
                        DXGI_ALPHA_MODE_PREMULTIPLIED,
                    )
                    .map_err(|e| e.to_string())?;
                self.ctx_menu_visual
                    .SetContent(&surface)
                    .map_err(|e| e.to_string())?;
                self.ctx_surface = Some(surface);
                self.ctx_surface_size = (phys_w, phys_h);
            }

            let matrix = Matrix3x2::translation(
                (menu.bounds.x * sf).round(),
                (menu.bounds.y * sf).round(),
            );
            let _ = self.ctx_menu_visual.SetTransform2(&matrix);

            let surface = self.ctx_surface.as_ref().unwrap();
            let mut offset = POINT::default();
            let dc: ID2D1DeviceContext = surface
                .BeginDraw(None, &mut offset)
                .map_err(|e| e.to_string())?;
            dc.SetDpi(96.0, 96.0);
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            dc.SetTransform(&Matrix3x2 {
                M11: sf,
                M12: 0.0,
                M21: 0.0,
                M22: sf,
                M31: offset.x as f32,
                M32: offset.y as f32,
            });
            dc.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            paint_context_menu_contents(&self.shared, &dc, menu, hover)?;

            surface.EndDraw().map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

pub(crate) unsafe fn paint_hud_contents(
    shared: &SharedGraphics,
    dc: &ID2D1DeviceContext,
    hud: &HudLayout,
    video_paused: bool,
    hover: HoverTarget,
) -> Result<(), String> {
    let pill_bg = dc
        .CreateSolidColorBrush(&color_rgba(20, 20, 24, 0.88), None)
        .map_err(|e| e.to_string())?;
    let pill_border = dc
        .CreateSolidColorBrush(&color_rgba(255, 255, 255, 0.10), None)
        .map_err(|e| e.to_string())?;
    let hover_bg = dc
        .CreateSolidColorBrush(&color_rgba(255, 255, 255, 0.13), None)
        .map_err(|e| e.to_string())?;
    let white = dc
        .CreateSolidColorBrush(&color_rgba(255, 255, 255, 1.0), None)
        .map_err(|e| e.to_string())?;
    let text_muted = dc
        .CreateSolidColorBrush(&color_rgba(221, 221, 226, 1.0), None)
        .map_err(|e| e.to_string())?;
    let track_bg = dc
        .CreateSolidColorBrush(&color_rgba(255, 255, 255, 0.24), None)
        .map_err(|e| e.to_string())?;
    let speed_bg = dc
        .CreateSolidColorBrush(&color_rgba(24, 24, 30, 0.96), None)
        .map_err(|e| e.to_string())?;
    let speed_border = dc
        .CreateSolidColorBrush(&color_rgba(72, 72, 82, 1.0), None)
        .map_err(|e| e.to_string())?;

    let pill_rr = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: 0.5,
            top: 0.5,
            right: hud.bounds.w - 0.5,
            bottom: hud.bounds.h - 0.5,
        },
        radiusX: HUD_RADIUS,
        radiusY: HUD_RADIUS,
    };
    dc.FillRoundedRectangle(&pill_rr, &pill_bg);
    dc.DrawRoundedRectangle(&pill_rr, &pill_border, 1.0, None);

    let prev_r = local_rect(hud.prev_btn, hud.bounds);
    if hover == HoverTarget::HudPrev {
        let rr = D2D1_ROUNDED_RECT {
            rect: to_d2d_rect(prev_r),
            radiusX: 7.0,
            radiusY: 7.0,
        };
        dc.FillRoundedRectangle(&rr, &hover_bg);
    }
    draw_chevron(dc, &white, prev_r.center(), true);

    let title_r = local_rect(hud.title_rect, hud.bounds);
    draw_text(
        &shared.dwrite_factory,
        dc,
        &shared.fmt_hud_title,
        &text_muted,
        &hud.title_text,
        title_r,
        true,
    );

    let next_r = local_rect(hud.next_btn, hud.bounds);
    if hover == HoverTarget::HudNext {
        let rr = D2D1_ROUNDED_RECT {
            rect: to_d2d_rect(next_r),
            radiusX: 7.0,
            radiusY: 7.0,
        };
        dc.FillRoundedRectangle(&rr, &hover_bg);
    }
    draw_chevron(dc, &white, next_r.center(), false);

    if let Some(ref v) = hud.video {
        let play_r = local_rect(v.play_btn, hud.bounds);
        if hover == HoverTarget::HudPlayPause {
            let rr = D2D1_ROUNDED_RECT {
                rect: to_d2d_rect(play_r),
                radiusX: 7.0,
                radiusY: 7.0,
            };
            dc.FillRoundedRectangle(&rr, &hover_bg);
        }
        if video_paused {
            draw_play_icon(&shared.d2d_factory, dc, &white, play_r.center());
        } else {
            draw_pause_icon(dc, &white, play_r.center());
        }

        draw_text(
            &shared.dwrite_factory,
            dc,
            &shared.fmt_hud_small_center,
            &text_muted,
            &v.cur_time_text,
            local_rect(v.cur_time_rect, hud.bounds),
            false,
        );

        draw_slider(
            dc,
            &track_bg,
            &white,
            local_rect(v.seek_track, hud.bounds),
            v.seek_ratio,
            hover == HoverTarget::HudSeek,
        );

        draw_text(
            &shared.dwrite_factory,
            dc,
            &shared.fmt_hud_small_center,
            &text_muted,
            &v.dur_time_text,
            local_rect(v.dur_time_rect, hud.bounds),
            false,
        );

        let speed_r = local_rect(v.speed_btn, hud.bounds);
        let speed_rr = D2D1_ROUNDED_RECT {
            rect: to_d2d_rect(speed_r),
            radiusX: 8.0,
            radiusY: 8.0,
        };
        dc.FillRoundedRectangle(
            &speed_rr,
            if hover == HoverTarget::HudSpeed {
                &hover_bg
            } else {
                &speed_bg
            },
        );
        dc.DrawRoundedRectangle(&speed_rr, &speed_border, 1.0, None);
        draw_text(
            &shared.dwrite_factory,
            dc,
            &shared.fmt_hud_small_center,
            &white,
            &v.speed_text,
            Rect::new(speed_r.x, speed_r.y, speed_r.w - 10.0, speed_r.h),
            false,
        );
        draw_down_arrow(
            dc,
            &text_muted,
            Vector2 {
                X: speed_r.right() - 10.0,
                Y: speed_r.y + speed_r.h * 0.5,
            },
        );

        draw_text(
            &shared.dwrite_factory,
            dc,
            &shared.fmt_hud_small,
            &text_muted,
            v.volume_label,
            local_rect(v.volume_label_rect, hud.bounds),
            false,
        );

        draw_slider(
            dc,
            &track_bg,
            &white,
            local_rect(v.volume_track, hud.bounds),
            v.volume_ratio,
            hover == HoverTarget::HudVolume,
        );
    }

    Ok(())
}

pub(crate) unsafe fn paint_speed_menu_contents(
    shared: &SharedGraphics,
    dc: &ID2D1DeviceContext,
    menu: &SpeedMenuLayout,
    active_rate: f64,
    hover: HoverTarget,
) -> Result<(), String> {
    let bg = dc
        .CreateSolidColorBrush(&color_rgba(20, 20, 24, 0.97), None)
        .map_err(|e| e.to_string())?;
    let border = dc
        .CreateSolidColorBrush(&color_rgba(68, 68, 76, 1.0), None)
        .map_err(|e| e.to_string())?;
    let hover_bg = dc
        .CreateSolidColorBrush(&color_rgba(48, 48, 56, 1.0), None)
        .map_err(|e| e.to_string())?;
    let active_bg = dc
        .CreateSolidColorBrush(&color_rgba(255, 255, 255, 0.16), None)
        .map_err(|e| e.to_string())?;
    let white = dc
        .CreateSolidColorBrush(&color_rgba(255, 255, 255, 1.0), None)
        .map_err(|e| e.to_string())?;

    let outer_rr = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: 0.5,
            top: 0.5,
            right: menu.bounds.w - 0.5,
            bottom: menu.bounds.h - 0.5,
        },
        radiusX: SPEED_POPUP_RADIUS,
        radiusY: SPEED_POPUP_RADIUS,
    };
    dc.FillRoundedRectangle(&outer_rr, &bg);
    dc.DrawRoundedRectangle(&outer_rr, &border, 1.0, None);

    for (idx, (rect, speed, label)) in menu.items.iter().enumerate() {
        let lr = local_rect(*rect, menu.bounds);
        let is_hover = hover == HoverTarget::SpeedOption(idx);
        let is_active = (*speed - active_rate).abs() < 1e-6;
        if is_hover || is_active {
            let rr = D2D1_ROUNDED_RECT {
                rect: to_d2d_rect(lr),
                radiusX: 5.0,
                radiusY: 5.0,
            };
            dc.FillRoundedRectangle(&rr, if is_hover { &hover_bg } else { &active_bg });
        }
        draw_text(
            &shared.dwrite_factory,
            dc,
            &shared.fmt_hud_small_center,
            &white,
            label,
            lr,
            false,
        );
    }
    Ok(())
}

pub(crate) unsafe fn paint_context_menu_contents(
    shared: &SharedGraphics,
    dc: &ID2D1DeviceContext,
    menu: &ContextMenuLayout,
    hover: HoverTarget,
) -> Result<(), String> {
    let bg_normal = dc
        .CreateSolidColorBrush(&color_rgba(20, 20, 24, 0.96), None)
        .map_err(|e| e.to_string())?;
    let bg_hover = dc
        .CreateSolidColorBrush(&color_rgba(42, 42, 48, 0.98), None)
        .map_err(|e| e.to_string())?;
    let border = dc
        .CreateSolidColorBrush(&color_rgba(51, 51, 56, 1.0), None)
        .map_err(|e| e.to_string())?;
    let white = dc
        .CreateSolidColorBrush(&color_rgba(255, 255, 255, 1.0), None)
        .map_err(|e| e.to_string())?;

    let mut buttons: Vec<(Rect, &str, bool)> = Vec::with_capacity(3);
    if let (Some(btn), Some(lbl)) = (menu.play_pause_btn, menu.play_pause_label) {
        buttons.push((btn, lbl, hover == HoverTarget::CtxPlayPause));
    }
    buttons.push((menu.lock_btn, menu.lock_label, hover == HoverTarget::CtxLock));
    buttons.push((menu.close_btn, menu.close_label, hover == HoverTarget::CtxClose));

    for (btn_rect, label, is_hover) in buttons {
        let lr = local_rect(btn_rect, menu.bounds);
        let rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: lr.x + 0.5,
                top: lr.y + 0.5,
                right: lr.right() - 0.5,
                bottom: lr.bottom() - 0.5,
            },
            radiusX: CTX_MENU_RADIUS,
            radiusY: CTX_MENU_RADIUS,
        };
        dc.FillRoundedRectangle(&rr, if is_hover { &bg_hover } else { &bg_normal });
        dc.DrawRoundedRectangle(&rr, &border, 1.0, None);
        draw_text(
            &shared.dwrite_factory,
            dc,
            &shared.fmt_menu,
            &white,
            label,
            Rect::new(lr.x + 14.0, lr.y, (lr.w - 28.0).max(20.0), lr.h),
            true,
        );
    }
    Ok(())
}

fn create_text_format(
    factory: &IDWriteFactory,
    size: f32,
    weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT,
    align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT,
    locale_name: &str,
) -> Result<IDWriteTextFormat, String> {
    let font = to_wide_null("Segoe UI");
    let locale = to_wide_null(locale_name);
    unsafe {
        let fmt = factory
            .CreateTextFormat(
                PCWSTR(font.as_ptr()),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                PCWSTR(locale.as_ptr()),
            )
            .map_err(|e| e.to_string())?;
        let _ = fmt.SetTextAlignment(align);
        let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        Ok(fmt)
    }
}

unsafe fn draw_text(
    factory: &IDWriteFactory,
    dc: &ID2D1DeviceContext,
    format: &IDWriteTextFormat,
    brush: &ID2D1SolidColorBrush,
    text: &str,
    rect: Rect,
    clip: bool,
) {
    let wide: Vec<u16> = text.encode_utf16().collect();
    if let Ok(layout) = factory.CreateTextLayout(&wide, format, rect.w.max(1.0), rect.h.max(1.0)) {
        let opts = if clip {
            D2D1_DRAW_TEXT_OPTIONS_CLIP
        } else {
            windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_NONE
        };
        dc.DrawTextLayout(
            Vector2 {
                X: rect.x,
                Y: rect.y,
            },
            &layout,
            brush,
            opts,
        );
    }
}

unsafe fn draw_chevron(
    dc: &ID2D1DeviceContext,
    brush: &ID2D1SolidColorBrush,
    center: crate::geometry::Point,
    left: bool,
) {
    let dx = if left { 3.5 } else { -3.5 };
    let tip = Vector2 {
        X: center.x - dx,
        Y: center.y,
    };
    let top = Vector2 {
        X: center.x + dx,
        Y: center.y - 6.0,
    };
    let bot = Vector2 {
        X: center.x + dx,
        Y: center.y + 6.0,
    };
    dc.DrawLine(top, tip, brush, 1.8, None);
    dc.DrawLine(tip, bot, brush, 1.8, None);
}

unsafe fn draw_down_arrow(
    dc: &ID2D1DeviceContext,
    brush: &ID2D1SolidColorBrush,
    center: Vector2,
) {
    let p0 = Vector2 {
        X: center.X - 3.2,
        Y: center.Y - 1.5,
    };
    let tip = Vector2 {
        X: center.X,
        Y: center.Y + 2.0,
    };
    let p1 = Vector2 {
        X: center.X + 3.2,
        Y: center.Y - 1.5,
    };
    dc.DrawLine(p0, tip, brush, 1.4, None);
    dc.DrawLine(tip, p1, brush, 1.4, None);
}

unsafe fn draw_play_icon(
    factory: &ID2D1Factory1,
    dc: &ID2D1DeviceContext,
    brush: &ID2D1SolidColorBrush,
    center: crate::geometry::Point,
) {
    let Ok(geo) = factory.CreatePathGeometry() else {
        return;
    };
    let Ok(sink) = geo.Open() else {
        return;
    };
    let p0 = Vector2 {
        X: center.x - 4.0,
        Y: center.y - 6.0,
    };
    let p1 = Vector2 {
        X: center.x + 6.0,
        Y: center.y,
    };
    let p2 = Vector2 {
        X: center.x - 4.0,
        Y: center.y + 6.0,
    };
    sink.BeginFigure(p0, D2D1_FIGURE_BEGIN_FILLED);
    sink.AddLine(p1);
    sink.AddLine(p2);
    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
    let _ = sink.Close();
    dc.FillGeometry(&geo, brush, None);
}

unsafe fn draw_pause_icon(
    dc: &ID2D1DeviceContext,
    brush: &ID2D1SolidColorBrush,
    center: crate::geometry::Point,
) {
    let left = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: center.x - 4.5,
            top: center.y - 5.5,
            right: center.x - 1.5,
            bottom: center.y + 5.5,
        },
        radiusX: 1.0,
        radiusY: 1.0,
    };
    let right = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: center.x + 1.5,
            top: center.y - 5.5,
            right: center.x + 4.5,
            bottom: center.y + 5.5,
        },
        radiusX: 1.0,
        radiusY: 1.0,
    };
    dc.FillRoundedRectangle(&left, brush);
    dc.FillRoundedRectangle(&right, brush);
}

unsafe fn draw_slider(
    dc: &ID2D1DeviceContext,
    track_bg: &ID2D1SolidColorBrush,
    fill_brush: &ID2D1SolidColorBrush,
    track: Rect,
    ratio: f32,
    hovered: bool,
) {
    let ratio = ratio.clamp(0.0, 1.0);
    let r = track.h * 0.5;
    let bg_rr = D2D1_ROUNDED_RECT {
        rect: to_d2d_rect(track),
        radiusX: r,
        radiusY: r,
    };
    dc.FillRoundedRectangle(&bg_rr, track_bg);

    let fill_w = (track.w * ratio).max(0.0);
    if fill_w > 0.5 {
        let fill_rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: track.x,
                top: track.y,
                right: track.x + fill_w,
                bottom: track.bottom(),
            },
            radiusX: r,
            radiusY: r,
        };
        dc.FillRoundedRectangle(&fill_rr, fill_brush);
    }

    let thumb_r = if hovered { 6.5 } else { 5.2 };
    let thumb = D2D1_ELLIPSE {
        point: Vector2 {
            X: track.x + fill_w,
            Y: track.y + r,
        },
        radiusX: thumb_r,
        radiusY: thumb_r,
    };
    dc.FillEllipse(&thumb, fill_brush);
}

#[cfg(test)]
mod screenshot_gen {
    use super::*;
    use crate::geometry::{Geometry, Point, Rect, Size, View};
    use crate::ui::{
        compute_context_menu_layout, compute_hud_layout, compute_speed_menu_layout, HoverTarget,
    };
    use windows::Win32::Graphics::Direct2D::Common::D2D1_GRADIENT_STOP;
    use windows::Win32::Graphics::Direct2D::{
        D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET,
        D2D1_BUFFER_PRECISION_8BPC_UNORM, D2D1_COLOR_INTERPOLATION_MODE_STRAIGHT,
        D2D1_COLOR_SPACE_SRGB, D2D1_EXTEND_MODE_CLAMP, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    };
    use windows::Win32::Graphics::Direct3D11::{
        ID3D11Texture2D, D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_MAPPED_SUBRESOURCE,
        D3D11_MAP_READ, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING,
    };
    use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
    use windows::Win32::Graphics::Dxgi::IDXGISurface;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};

    unsafe fn render_scene_to_png<F>(
        shared: &SharedGraphics,
        width: u32,
        height: u32,
        out_path: &std::path::Path,
        draw_fn: F,
    ) where
        F: FnOnce(&ID2D1DeviceContext, f32, f32),
    {
        let tex_desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut rt_tex: Option<ID3D11Texture2D> = None;
        shared
            .d3d_device
            .CreateTexture2D(&tex_desc, None, Some(&mut rt_tex))
            .unwrap();
        let rt_tex = rt_tex.unwrap();

        let staging_desc = D3D11_TEXTURE2D_DESC {
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..tex_desc
        };
        let mut staging_tex: Option<ID3D11Texture2D> = None;
        shared
            .d3d_device
            .CreateTexture2D(&staging_desc, None, Some(&mut staging_tex))
            .unwrap();
        let staging_tex = staging_tex.unwrap();

        let dxgi_surface: IDXGISurface = rt_tex.cast().unwrap();
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            ..Default::default()
        };
        let target_bmp = shared
            .d2d_context
            .CreateBitmapFromDxgiSurface(&dxgi_surface, Some(&props))
            .unwrap();

        let dc = &shared.d2d_context;
        dc.SetTarget(&target_bmp);
        dc.SetDpi(96.0, 96.0);
        dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        dc.BeginDraw();
        dc.SetTransform(&Matrix3x2::identity());
        draw_fn(dc, width as f32, height as f32);
        dc.EndDraw(None, None).unwrap();
        dc.SetTarget(None);

        let imm = shared.d3d_device.GetImmediateContext().unwrap();
        imm.CopyResource(&staging_tex, &rt_tex);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        imm.Map(&staging_tex, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
            .unwrap();

        let mut rgba = vec![0u8; (width * height * 4) as usize];
        let src_ptr = mapped.pData as *const u8;
        let row_pitch = mapped.RowPitch as usize;
        for y in 0..height as usize {
            let src_row = std::slice::from_raw_parts(src_ptr.add(y * row_pitch), (width * 4) as usize);
            let dst_row = &mut rgba[y * (width as usize * 4)..(y + 1) * (width as usize * 4)];
            for (s, d) in src_row.chunks_exact(4).zip(dst_row.chunks_exact_mut(4)) {
                d[0] = s[2];
                d[1] = s[1];
                d[2] = s[0];
                d[3] = 255;
            }
        }
        imm.Unmap(&staging_tex, 0);

        if let Some(parent) = out_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        image::save_buffer(out_path, &rgba, width, height, image::ColorType::Rgba8).unwrap();
    }

    unsafe fn draw_desktop_backdrop(dc: &ID2D1DeviceContext, w: f32, h: f32) {
        let stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: color_rgba(15, 21, 36, 1.0),
            },
            D2D1_GRADIENT_STOP {
                position: 0.55,
                color: color_rgba(22, 30, 52, 1.0),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: color_rgba(14, 18, 30, 1.0),
            },
        ];
        let col = dc
            .CreateGradientStopCollection(
                &stops,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_BUFFER_PRECISION_8BPC_UNORM,
                D2D1_EXTEND_MODE_CLAMP,
                D2D1_COLOR_INTERPOLATION_MODE_STRAIGHT,
            )
            .unwrap();
        let brush = dc.CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: Vector2 { X: 0.0, Y: 0.0 },
            endPoint: Vector2 { X: w, Y: h },
        }, None, &col).unwrap();
        dc.FillRectangle(&D2D_RECT_F { left: 0.0, top: 0.0, right: w, bottom: h }, &brush);

        // Ambient wallpaper blooms
        let glow1 = dc.CreateSolidColorBrush(&color_rgba(74, 124, 240, 0.14), None).unwrap();
        let glow2 = dc.CreateSolidColorBrush(&color_rgba(156, 86, 232, 0.12), None).unwrap();
        dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { X: w * 0.22, Y: h * 0.25 }, radiusX: 300.0, radiusY: 220.0 }, &glow1);
        dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { X: w * 0.80, Y: h * 0.72 }, radiusX: 320.0, radiusY: 240.0 }, &glow2);

        // Minimal Windows 11 taskbar strip at bottom
        let tb = dc.CreateSolidColorBrush(&color_rgba(16, 18, 26, 0.86), None).unwrap();
        let tb_line = dc.CreateSolidColorBrush(&color_rgba(255, 255, 255, 0.08), None).unwrap();
        dc.FillRectangle(&D2D_RECT_F { left: 0.0, top: h - 42.0, right: w, bottom: h }, &tb);
        dc.DrawLine(Vector2 { X: 0.0, Y: h - 42.0 }, Vector2 { X: w, Y: h - 42.0 }, &tb_line, 1.0, None);

        // Taskbar icons centered
        let icon_colors = [
            color_rgba(56, 166, 255, 0.9),
            color_rgba(244, 190, 65, 0.9),
            color_rgba(92, 134, 255, 0.95),
            color_rgba(230, 234, 245, 0.95),
        ];
        let start_x = w * 0.5 - (icon_colors.len() as f32 * 38.0) * 0.5;
        for (i, c) in icon_colors.iter().enumerate() {
            let b = dc.CreateSolidColorBrush(c, None).unwrap();
            let ix = start_x + i as f32 * 38.0;
            let rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: ix + 8.0, top: h - 32.0, right: ix + 30.0, bottom: h - 10.0 },
                radiusX: 5.0,
                radiusY: 5.0,
            };
            dc.FillRoundedRectangle(&rr, &b);
            if i == 3 {
                // Active indicator pill under Pictorial taskbar icon
                let pill = dc.CreateSolidColorBrush(&color_rgba(120, 184, 255, 1.0), None).unwrap();
                let pr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F { left: ix + 13.0, top: h - 6.0, right: ix + 25.0, bottom: h - 3.0 },
                    radiusX: 1.5,
                    radiusY: 1.5,
                };
                dc.FillRoundedRectangle(&pr, &pill);
            }
        }
    }

    unsafe fn draw_sunset_photo(shared: &SharedGraphics, dc: &ID2D1DeviceContext, r: Rect) {
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: color_rgba(28, 36, 78, 1.0) },
            D2D1_GRADIENT_STOP { position: 0.48, color: color_rgba(198, 92, 108, 1.0) },
            D2D1_GRADIENT_STOP { position: 0.72, color: color_rgba(248, 168, 96, 1.0) },
            D2D1_GRADIENT_STOP { position: 1.0, color: color_rgba(32, 38, 66, 1.0) },
        ];
        let col = dc
            .CreateGradientStopCollection(
                &stops,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_BUFFER_PRECISION_8BPC_UNORM,
                D2D1_EXTEND_MODE_CLAMP,
                D2D1_COLOR_INTERPOLATION_MODE_STRAIGHT,
            )
            .unwrap();
        let sky = dc.CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: Vector2 { X: r.x, Y: r.y },
            endPoint: Vector2 { X: r.x, Y: r.bottom() },
        }, None, &col).unwrap();
        dc.FillRectangle(&to_d2d_rect(r), &sky);

        // Glowing sun
        let sun_glow = dc.CreateSolidColorBrush(&color_rgba(255, 224, 150, 0.32), None).unwrap();
        let sun = dc.CreateSolidColorBrush(&color_rgba(255, 238, 190, 0.96), None).unwrap();
        dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { X: r.x + r.w * 0.62, Y: r.y + r.h * 0.48 }, radiusX: 88.0, radiusY: 88.0 }, &sun_glow);
        dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { X: r.x + r.w * 0.62, Y: r.y + r.h * 0.48 }, radiusX: 44.0, radiusY: 44.0 }, &sun);

        // Back mountain silhouette
        let draw_poly = |pts: &[(f32, f32)], col: D2D1_COLOR_F| {
            let geo = shared.d2d_factory.CreatePathGeometry().unwrap();
            let sink = geo.Open().unwrap();
            sink.BeginFigure(Vector2 { X: r.x + pts[0].0 * r.w, Y: r.y + pts[0].1 * r.h }, D2D1_FIGURE_BEGIN_FILLED);
            for &(px, py) in &pts[1..] {
                sink.AddLine(Vector2 { X: r.x + px * r.w, Y: r.y + py * r.h });
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close().unwrap();
            let b = dc.CreateSolidColorBrush(&col, None).unwrap();
            dc.FillGeometry(&geo, &b, None);
        };

        draw_poly(
            &[(0.0, 0.72), (0.18, 0.46), (0.36, 0.62), (0.55, 0.40), (0.76, 0.58), (0.92, 0.45), (1.0, 0.56), (1.0, 0.74), (0.0, 0.74)],
            color_rgba(68, 48, 86, 0.85),
        );
        draw_poly(
            &[(0.0, 0.74), (0.14, 0.56), (0.31, 0.69), (0.48, 0.52), (0.68, 0.70), (0.86, 0.55), (1.0, 0.68), (1.0, 0.76), (0.0, 0.76)],
            color_rgba(32, 28, 56, 0.96),
        );

        // Lake reflection strip
        let water = dc.CreateSolidColorBrush(&color_rgba(24, 30, 58, 0.92), None).unwrap();
        dc.FillRectangle(&D2D_RECT_F { left: r.x, top: r.y + r.h * 0.74, right: r.right(), bottom: r.bottom() }, &water);
        let shimmer = dc.CreateSolidColorBrush(&color_rgba(255, 200, 128, 0.42), None).unwrap();
        for i in 0..8 {
            let y = r.y + r.h * (0.76 + i as f32 * 0.026);
            let half = (52.0 - i as f32 * 4.5).max(8.0);
            dc.DrawLine(
                Vector2 { X: r.x + r.w * 0.62 - half, Y: y },
                Vector2 { X: r.x + r.w * 0.62 + half, Y: y },
                &shimmer,
                2.2,
                None,
            );
        }
    }

    unsafe fn draw_video_frame(shared: &SharedGraphics, dc: &ID2D1DeviceContext, r: Rect) {
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: color_rgba(12, 16, 34, 1.0) },
            D2D1_GRADIENT_STOP { position: 0.55, color: color_rgba(28, 22, 68, 1.0) },
            D2D1_GRADIENT_STOP { position: 1.0, color: color_rgba(12, 14, 24, 1.0) },
        ];
        let col = dc
            .CreateGradientStopCollection(
                &stops,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_BUFFER_PRECISION_8BPC_UNORM,
                D2D1_EXTEND_MODE_CLAMP,
                D2D1_COLOR_INTERPOLATION_MODE_STRAIGHT,
            )
            .unwrap();
        let bg = dc.CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: Vector2 { X: r.x, Y: r.y },
            endPoint: Vector2 { X: r.right(), Y: r.bottom() },
        }, None, &col).unwrap();
        dc.FillRectangle(&to_d2d_rect(r), &bg);

        // Neon horizon & synthwave perspective grid
        let horizon_y = r.y + r.h * 0.62;
        let neon_pink = dc.CreateSolidColorBrush(&color_rgba(255, 76, 152, 0.45), None).unwrap();
        let neon_cyan = dc.CreateSolidColorBrush(&color_rgba(64, 224, 255, 0.35), None).unwrap();
        let orb = dc.CreateSolidColorBrush(&color_rgba(255, 118, 166, 0.85), None).unwrap();
        dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { X: r.x + r.w * 0.5, Y: horizon_y - 24.0 }, radiusX: 68.0, radiusY: 68.0 }, &orb);

        // City silhouette along horizon
        let bldg = dc.CreateSolidColorBrush(&color_rgba(14, 16, 30, 1.0), None).unwrap();
        let heights = [0.16, 0.28, 0.18, 0.34, 0.22, 0.14, 0.30, 0.24, 0.38, 0.20, 0.26, 0.15];
        let bw = r.w / heights.len() as f32;
        for (i, &hf) in heights.iter().enumerate() {
            let bx = r.x + i as f32 * bw;
            dc.FillRectangle(&D2D_RECT_F { left: bx + 2.0, top: horizon_y - r.h * hf, right: bx + bw - 2.0, bottom: horizon_y }, &bldg);
        }

        // Perspective grid lines below horizon
        for i in 1..=6 {
            let t = i as f32 / 6.0;
            let y = horizon_y + (t * t) * (r.bottom() - horizon_y);
            dc.DrawLine(Vector2 { X: r.x, Y: y }, Vector2 { X: r.right(), Y: y }, &neon_pink, 1.2, None);
        }
        for i in -5..=5 {
            let top_x = r.x + r.w * 0.5 + i as f32 * 36.0;
            let bot_x = r.x + r.w * 0.5 + i as f32 * 140.0;
            dc.DrawLine(
                Vector2 { X: top_x.clamp(r.x, r.right()), Y: horizon_y },
                Vector2 { X: bot_x.clamp(r.x, r.right()), Y: r.bottom() },
                &neon_cyan,
                1.1,
                None,
            );
        }

        // Clean title watermark inside cinema frame
        let fg = dc.CreateSolidColorBrush(&color_rgba(255, 255, 255, 0.88), None).unwrap();
        draw_text(&shared.dwrite_factory, dc, &shared.fmt_open, &fg, "4K 60 FPS · Hardware DXVA Playback", Rect::new(r.x, r.y + 18.0, r.w, 28.0), false);
    }

    unsafe fn draw_code_editor_background(shared: &SharedGraphics, dc: &ID2D1DeviceContext, w: f32, h: f32) {
        let win_r = Rect::new(56.0, 38.0, w - 112.0, h - 102.0);
        let bg = dc.CreateSolidColorBrush(&color_rgba(24, 26, 34, 0.98), None).unwrap();
        let sidebar = dc.CreateSolidColorBrush(&color_rgba(19, 21, 28, 1.0), None).unwrap();
        let titlebar = dc.CreateSolidColorBrush(&color_rgba(16, 18, 24, 1.0), None).unwrap();
        let border = dc.CreateSolidColorBrush(&color_rgba(255, 255, 255, 0.08), None).unwrap();

        let rr = D2D1_ROUNDED_RECT { rect: to_d2d_rect(win_r), radiusX: 10.0, radiusY: 10.0 };
        dc.FillRoundedRectangle(&rr, &bg);
        dc.FillRectangle(&D2D_RECT_F { left: win_r.x, top: win_r.y, right: win_r.right(), bottom: win_r.y + 34.0 }, &titlebar);
        dc.FillRectangle(&D2D_RECT_F { left: win_r.x, top: win_r.y + 34.0, right: win_r.x + 190.0, bottom: win_r.bottom() }, &sidebar);
        dc.DrawRoundedRectangle(&rr, &border, 1.0, None);

        let muted = dc.CreateSolidColorBrush(&color_rgba(145, 154, 174, 0.9), None).unwrap();
        draw_text(&shared.dwrite_factory, dc, &shared.fmt_hud_small, &muted, "workspace — main.rs", Rect::new(win_r.x + 16.0, win_r.y, 260.0, 34.0), false);

        // Faux sidebar items
        let item_b = dc.CreateSolidColorBrush(&color_rgba(255, 255, 255, 0.12), None).unwrap();
        for i in 0..8 {
            let y = win_r.y + 56.0 + i as f32 * 26.0;
            let len = [95.0, 120.0, 82.0, 110.0, 74.0, 128.0, 90.0, 102.0][i];
            let lr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: win_r.x + 22.0, top: y, right: win_r.x + 22.0 + len, bottom: y + 10.0 },
                radiusX: 4.0,
                radiusY: 4.0,
            };
            dc.FillRoundedRectangle(&lr, &item_b);
        }

        // Syntax-highlighted code bars
        let colors = [
            color_rgba(198, 120, 221, 0.75),
            color_rgba(97, 175, 239, 0.78),
            color_rgba(152, 195, 121, 0.72),
            color_rgba(229, 192, 123, 0.72),
            color_rgba(171, 178, 191, 0.45),
        ];
        for row in 0..17 {
            let y = win_r.y + 62.0 + row as f32 * 28.0;
            let indent = ((row % 4) as f32) * 20.0;
            let mut x = win_r.x + 224.0 + indent;
            for seg in 0..3 {
                let seg_w = 55.0 + (((row * 37 + seg * 53) % 110) as f32);
                if x + seg_w > win_r.right() - 40.0 {
                    break;
                }
                let cb = dc.CreateSolidColorBrush(&colors[(row + seg) % colors.len()], None).unwrap();
                let sr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F { left: x, top: y, right: x + seg_w, bottom: y + 10.0 },
                    radiusX: 4.0,
                    radiusY: 4.0,
                };
                dc.FillRoundedRectangle(&sr, &cb);
                x += seg_w + 14.0;
            }
        }
    }

    #[test]
    #[ignore]
    fn render_readme_screenshots() {
        use crate::i18n::{STRINGS_EN, STRINGS_RU};

        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let root_out = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("docs")
                .join("screenshots");

            let variants = [
                (root_out.clone(), &STRINGS_RU),
                (root_out.join("en"), &STRINGS_EN),
            ];

            for (out_dir, strings) in variants {
                let shared = SharedGraphics::new(strings.locale).expect("SharedGraphics");

                // 1. Frameless image viewer + floating HUD
                render_scene_to_png(&shared, 1200, 720, &out_dir.join("viewer-hud.png"), |dc, w, h| {
                    draw_desktop_backdrop(dc, w, h);
                    let img_w = 720.0;
                    let img_h = 440.0;
                    let center = Point::new(w * 0.5, h * 0.44);
                    let img_r = Rect::new(center.x - img_w * 0.5, center.y - img_h * 0.5, img_w, img_h);
                    draw_sunset_photo(&shared, dc, img_r);

                    let g = Geometry { image: Size::new(img_w, img_h), box_size: Size::new(img_w, img_h) };
                    let view = View { scale: 1.0, center };
                    let screen = Rect::new(0.0, 0.0, w, h);
                    let hud = compute_hud_layout(g, view, screen, 1, 14, "mountain_sunset.jpg", false, 0.0, 0.0, 1.0, 1.0, strings);
                    dc.SetTransform(&Matrix3x2::translation(hud.bounds.x, hud.bounds.y));
                    let _ = paint_hud_contents(&shared, dc, &hud, true, HoverTarget::HudNext);
                    dc.SetTransform(&Matrix3x2::identity());
                });

                // 2. Video player HUD + open speed selector
                render_scene_to_png(&shared, 1200, 720, &out_dir.join("video-controls.png"), |dc, w, h| {
                    draw_desktop_backdrop(dc, w, h);
                    let vid_w = 768.0;
                    let vid_h = 432.0;
                    let center = Point::new(w * 0.5, h * 0.42);
                    let vid_r = Rect::new(center.x - vid_w * 0.5, center.y - vid_h * 0.5, vid_w, vid_h);
                    draw_video_frame(&shared, dc, vid_r);

                    let g = Geometry { image: Size::new(vid_w, vid_h), box_size: Size::new(vid_w, vid_h) };
                    let view = View { scale: 1.0, center };
                    let screen = Rect::new(0.0, 0.0, w, h);
                    let hud = compute_hud_layout(g, view, screen, 0, 5, "promo_reel.mp4", true, 42.0, 135.0, 1.5, 0.8, strings);
                    dc.SetTransform(&Matrix3x2::translation(hud.bounds.x, hud.bounds.y));
                    let _ = paint_hud_contents(&shared, dc, &hud, false, HoverTarget::HudSpeed);

                    if let Some(ref v) = hud.video {
                        let speed_menu = compute_speed_menu_layout(v.speed_btn, screen);
                        dc.SetTransform(&Matrix3x2::translation(speed_menu.bounds.x, speed_menu.bounds.y));
                        let _ = paint_speed_menu_contents(&shared, dc, &speed_menu, 1.5, HoverTarget::SpeedOption(2));
                    }
                    dc.SetTransform(&Matrix3x2::identity());
                });

                // 3. Pinned always-on-top compact window over code editor + context menu
                render_scene_to_png(&shared, 1200, 720, &out_dir.join("pinned-mode.png"), |dc, w, h| {
                    draw_desktop_backdrop(dc, w, h);
                    draw_code_editor_background(&shared, dc, w, h);

                    let pin_r = Rect::new(w - 430.0, 72.0, 350.0, 224.0);
                    let shadow = dc.CreateSolidColorBrush(&color_rgba(0, 0, 0, 0.42), None).unwrap();
                    dc.FillRectangle(&D2D_RECT_F { left: pin_r.x + 4.0, top: pin_r.y + 8.0, right: pin_r.right() + 6.0, bottom: pin_r.bottom() + 10.0 }, &shadow);
                    draw_sunset_photo(&shared, dc, pin_r);

                    let menu = compute_context_menu_layout(
                        Point::new(pin_r.x + 128.0, pin_r.y + 116.0),
                        Rect::new(0.0, 0.0, w, h),
                        true,
                        false,
                        true,
                        strings,
                    );
                    dc.SetTransform(&Matrix3x2::translation(menu.bounds.x, menu.bounds.y));
                    let _ = paint_context_menu_contents(&shared, dc, &menu, HoverTarget::CtxLock);
                    dc.SetTransform(&Matrix3x2::identity());
                });
            }
        }
    }
}
