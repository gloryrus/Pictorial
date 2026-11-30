use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Media::MediaFoundation::{
    MF_MEDIA_ENGINE_EVENT_CANPLAY, MF_MEDIA_ENGINE_EVENT_DURATIONCHANGE,
    MF_MEDIA_ENGINE_EVENT_ENDED, MF_MEDIA_ENGINE_EVENT_ERROR,
    MF_MEDIA_ENGINE_EVENT_FIRSTFRAMEREADY, MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA,
    MF_MEDIA_ENGINE_EVENT_PAUSE, MF_MEDIA_ENGINE_EVENT_PLAY, MF_MEDIA_ENGINE_EVENT_PLAYING,
    MF_MEDIA_ENGINE_EVENT_SEEKED, MF_MEDIA_ENGINE_EVENT_TIMEUPDATE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ADD,
    VK_CONTROL, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_LMENU, VK_LWIN, VK_MENU, VK_NUMPAD0,
    VK_OEM_MINUS, VK_OEM_PLUS, VK_RIGHT, VK_RMENU, VK_RWIN, VK_SHIFT, VK_SPACE, VK_SUBTRACT,
};
use windows::Win32::UI::Shell::{DragFinish, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    KillTimer, LoadCursorW, SetCursor, SetTimer, ShowWindow, IDC_ARROW, IDC_HAND, IDC_SIZEALL,
    SC_CLOSE, SIZE_MINIMIZED, SIZE_RESTORED, SW_SHOW, WA_INACTIVE, WM_ACTIVATE, WM_CAPTURECHANGED,
    WM_CLOSE, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_DROPFILES, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONUP, WM_SETCURSOR,
    WM_SETFOCUS, WM_SHOWWINDOW, WM_SIZE, WM_SYSCOMMAND, WM_TIMER,
};

use crate::geometry::{
    active_work_area, clamp, compute_compact_lock_layout, intersect_rects,
    keep_view_visible_with_geometry, logical_work_areas, make_geometry_for, media_rect_for,
    union_rects, Geometry, OverlaySnapshot, Point, Rect, Size, View, HUD_HIDE_DELAY_MS, MAX_SCALE,
    MIN_SCALE, START_WINDOW_SIZE, WHEEL_ZOOM_SPEED, ZOOM_EPS, ZOOM_SMOOTHING,
};
use crate::i18n::Strings;
use crate::image_loader::{
    rasterize_svg, AsyncImageLoader, ImageFrame, LoadedImage, WM_APP_IMAGE_LOADED,
};
use crate::media::{
    basename, list_folder_media, media_kind_of, same_path, MediaKind, MediaSizeCache,
    DEFAULT_VIDEO_SIZE,
};
use crate::prefs::{is_supported_playback_rate, save_preferences, AppPreferences};
use crate::renderer::{SharedGraphics, WindowRenderer};
use crate::ui::{
    compute_context_menu_layout, compute_hud_layout, compute_speed_menu_layout, hit_test_hud,
    open_button_rect, slider_ratio, ContextMenuLayout, HoverTarget, HudLayout, SpeedMenuLayout,
    CTX_MENU_RADIUS, HUD_RADIUS, OPEN_BUTTON_RADIUS, SPEED_POPUP_RADIUS,
};
use crate::video::{VideoPlayer, WM_APP_VIDEO_EVENT};
use crate::win_util::{
    cursor_screen_pos, disable_window_border, enumerate_monitors, extract_dropped_media_files,
    monitor_at_screen_point, select_startup_monitor, set_window_bounds_clean,
    set_window_hit_regions, set_window_title, set_window_topmost_clean, HitRegion, MonitorInfo,
};

pub const APP_NAME: &str = "Pictorial";

const WM_MOUSELEAVE: u32 = 0x02A3;
const TIMER_FRAME: usize = 1;
const TIMER_HUD_HIDE: usize = 2;
const TIMER_ANIM_IMAGE: usize = 3;
const TIMER_BORDER_RECHECK: usize = 4;
const VIDEO_TIME_UPDATE_INTERVAL_MS: u128 = 200;

#[derive(Clone, Debug)]
pub enum DeferredAction {
    None,
    CloseWindow,
    OpenFileDialog,
    OpenAdditionalFiles(Vec<PathBuf>),
    WindowDestroyed,
}

#[derive(Clone, Copy)]
struct ZoomAnchor {
    cursor: Point,
    image_point: Point,
}

#[derive(Clone, Copy)]
enum SliderDrag {
    Seek,
    Volume,
}

enum ActiveVisualMedia {
    None,
    StaticImage {
        nat_w: u32,
        nat_h: u32,
    },
    AnimatedImage {
        frames: Vec<ImageFrame>,
        frame_index: usize,
    },
    Svg {
        tree: Box<resvg::usvg::Tree>,
        nat_w: f32,
        nat_h: f32,
        rendered_w: u32,
        rendered_h: u32,
    },
    Video,
}

pub struct SharedAppContext {
    pub graphics: Rc<SharedGraphics>,
    pub image_loader: AsyncImageLoader,
    pub prefs: RefCell<AppPreferences>,
    pub strings: &'static Strings,
}

pub struct ViewerWindow {
    hwnd: HWND,
    ctx: Rc<SharedAppContext>,
    renderer: WindowRenderer,

    // Folder & selection state
    files: Vec<PathBuf>,
    index: usize,
    size_cache: MediaSizeCache,

    // Display geometry (strictly bounded to one active monitor at a time)
    current_monitor: MonitorInfo,
    scale_factor: f32,
    virtual_rect: Rect,
    work_areas: Vec<Rect>,
    canvas: Size,
    view: View,
    cascade_offset: Point,
    rotation: u16,
    natural: Option<Size>,
    geometry: Option<Geometry>,
    did_place_first_media: bool,
    media_ready: bool,
    has_current_layout: bool,

    // Zoom animation
    target_scale: f32,
    zoom_anchor: Option<ZoomAnchor>,
    zoom_animating: bool,
    last_frame_tick: Instant,

    // Interaction state
    locked: bool,
    overlay_snapshot: Option<OverlaySnapshot>,
    dragging: bool,
    drag_last_client: Point,
    slider_drag: Option<SliderDrag>,
    mouse_tracked: bool,
    hover: HoverTarget,

    // HUD & Menus
    hud_active: bool,
    hud_opacity: f32,
    hud_layout: Option<HudLayout>,
    ctx_menu_anchor: Option<Point>,
    ctx_menu_layout: Option<ContextMenuLayout>,
    speed_menu_open: bool,
    speed_menu_layout: Option<SpeedMenuLayout>,

    // Media instances
    active_media: ActiveVisualMedia,
    current_image_load_id: u64,
    video_session_seq: u32,
    video_player: Option<VideoPlayer>,
    video_duration: f64,
    video_time: f64,
    video_paused: bool,
    video_error: bool,
    last_video_time_render: Instant,
    resume_video_on_visible: bool,
    minimized: bool,

    // Dirty flags
    hud_dirty: bool,
    frame_timer_running: bool,
    modal_dialog_open: bool,
}

impl ViewerWindow {
    pub fn new(
        hwnd: HWND,
        ctx: Rc<SharedAppContext>,
        initial_file: Option<PathBuf>,
        cascade_index: usize,
    ) -> Result<Self, String> {
        let renderer = WindowRenderer::new(hwnd, Rc::clone(&ctx.graphics))?;
        let monitors = enumerate_monitors();
        let preferred_mon = ctx.prefs.borrow().monitor.clone();
        let startup_monitor =
            select_startup_monitor(&monitors, preferred_mon.as_ref(), cursor_screen_pos());

        let step = (cascade_index % 5) as f32 * 28.0;
        let cascade_offset = Point::new(step, step);

        let mut app = Self {
            hwnd,
            ctx,
            renderer,
            files: Vec::new(),
            index: 0,
            size_cache: MediaSizeCache::default(),
            scale_factor: startup_monitor.scale_factor,
            current_monitor: startup_monitor.clone(),
            virtual_rect: Rect::new(0.0, 0.0, START_WINDOW_SIZE, START_WINDOW_SIZE),
            work_areas: Vec::new(),
            canvas: Size::new(START_WINDOW_SIZE, START_WINDOW_SIZE),
            view: View {
                scale: 1.0,
                center: Point::new(START_WINDOW_SIZE * 0.5, START_WINDOW_SIZE * 0.5),
            },
            cascade_offset,
            rotation: 0,
            natural: None,
            geometry: None,
            did_place_first_media: false,
            media_ready: false,
            has_current_layout: false,
            target_scale: 1.0,
            zoom_anchor: None,
            zoom_animating: false,
            last_frame_tick: Instant::now(),
            locked: false,
            overlay_snapshot: None,
            dragging: false,
            drag_last_client: Point::default(),
            slider_drag: None,
            mouse_tracked: false,
            hover: HoverTarget::None,
            hud_active: false,
            hud_opacity: 0.0,
            hud_layout: None,
            ctx_menu_anchor: None,
            ctx_menu_layout: None,
            speed_menu_open: false,
            speed_menu_layout: None,
            active_media: ActiveVisualMedia::None,
            current_image_load_id: 0,
            video_session_seq: 0,
            video_player: None,
            video_duration: 0.0,
            video_time: 0.0,
            video_paused: true,
            video_error: false,
            last_video_time_render: Instant::now(),
            resume_video_on_visible: false,
            minimized: false,
            hud_dirty: true,
            frame_timer_running: false,
            modal_dialog_open: false,
        };

        app.prepare_virtual_overlay(Some(startup_monitor));

        if let Some(path) = initial_file {
            app.open_path(&path);
        } else {
            app.update_window_title();
            app.render_empty_state();
            app.apply_hit_regions();
            app.renderer.commit();
        }

        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        disable_window_border(hwnd);
        app.schedule_border_recheck();

        Ok(app)
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    fn current_path(&self) -> Option<&PathBuf> {
        self.files.get(self.index)
    }

    fn is_video(&self) -> bool {
        self.current_path()
            .map(|p| media_kind_of(p) == MediaKind::Video)
            .unwrap_or(false)
    }

    fn update_window_title(&self) {
        let title = if let Some(path) = self.current_path() {
            format!("{APP_NAME} — {}", basename(path))
        } else {
            APP_NAME.to_string()
        };
        set_window_title(self.hwnd, &title);
    }

    fn remember_current_monitor(&mut self) {
        let center_screen_x = (self.virtual_rect.x + self.view.center.x * self.scale_factor).round() as i32;
        let center_screen_y = (self.virtual_rect.y + self.view.center.y * self.scale_factor).round() as i32;
        if let Some(mon) = monitor_at_screen_point(center_screen_x, center_screen_y) {
            self.current_monitor = mon;
        }
        let pref = self.current_monitor.to_preference();
        let mut prefs = self.ctx.prefs.borrow_mut();
        if prefs.monitor.as_ref() != Some(&pref) {
            prefs.monitor = Some(pref);
            save_preferences(&prefs);
        }
    }

    fn logical_work_areas(&self) -> Vec<Rect> {
        logical_work_areas(&self.work_areas, self.virtual_rect, self.scale_factor)
    }

    fn active_work_area(&self, point: Option<Point>) -> Option<Rect> {
        let areas = self.logical_work_areas();
        active_work_area(&areas, point.unwrap_or(self.view.center))
    }

    fn ui_clamp_area(&self, point: Option<Point>) -> Rect {
        if self.locked {
            Rect::new(0.0, 0.0, self.canvas.w, self.canvas.h)
        } else {
            self.active_work_area(point)
                .unwrap_or_else(|| Rect::new(0.0, 0.0, self.canvas.w, self.canvas.h))
        }
    }

    fn center_on_active_monitor(&self) -> Point {
        if let Some(area) = self.active_work_area(None) {
            area.center()
        } else {
            Point::new(self.canvas.w * 0.5, self.canvas.h * 0.5)
        }
    }

    /// Spans the entire multi-monitor virtual desktop edge-to-edge (0px screen
    /// margin) so media can be dragged and pinned seamlessly across monitors,
    /// while initial opening size remains bounded to the active single monitor.
    fn prepare_virtual_overlay(&mut self, preferred_startup: Option<MonitorInfo>) {
        let monitors = enumerate_monitors();
        let preferred_mon = self.ctx.prefs.borrow().monitor.clone();
        let target_mon = preferred_startup.unwrap_or_else(|| {
            select_startup_monitor(&monitors, preferred_mon.as_ref(), cursor_screen_pos())
        });

        let sf = if target_mon.scale_factor > 0.0 {
            target_mon.scale_factor
        } else {
            1.0
        };

        let monitor_rects: Vec<Rect> = monitors.iter().map(|m| m.monitor_rect).collect();
        let full_virtual = union_rects(&monitor_rects).unwrap_or(target_mon.monitor_rect);

        self.current_monitor = target_mon.clone();
        self.scale_factor = sf;
        self.virtual_rect = full_virtual;
        self.work_areas = monitors.iter().map(|m| m.work_area).collect();
        self.canvas = Size::new(
            (full_virtual.w / sf).floor().max(START_WINDOW_SIZE),
            (full_virtual.h / sf).floor().max(START_WINDOW_SIZE),
        );

        if !self.did_place_first_media {
            self.view.center = Point::new(
                (target_mon.work_area.x + target_mon.work_area.w * 0.5 - full_virtual.x) / sf,
                (target_mon.work_area.y + target_mon.work_area.h * 0.5 - full_virtual.y) / sf,
            );
        }

        set_window_bounds_clean(
            self.hwnd,
            full_virtual.x.round() as i32,
            full_virtual.y.round() as i32,
            full_virtual.w.round() as i32,
            full_virtual.h.round() as i32,
            false,
        );
    }

    fn schedule_border_recheck(&self) {
        unsafe {
            let _ = SetTimer(Some(self.hwnd), TIMER_BORDER_RECHECK, 80, None);
        }
    }

    fn update_frame_timer(&mut self) {
        let hud_target = self.target_hud_opacity();
        let hud_animating = (self.hud_opacity - hud_target).abs() > 0.01;
        let video_playing =
            self.video_player.is_some() && !self.video_paused && !self.minimized && !self.video_error;

        let should_run = self.zoom_animating || hud_animating || video_playing;
        if should_run && !self.frame_timer_running {
            self.last_frame_tick = Instant::now();
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_FRAME, 16, None);
            }
            self.frame_timer_running = true;
        } else if !should_run && self.frame_timer_running {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_FRAME);
            }
            self.frame_timer_running = false;
        }
    }

    fn stop_anim_image_timer(&self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_ANIM_IMAGE);
        }
    }

    fn schedule_anim_image_timer(&self, delay_ms: u32) {
        if self.minimized {
            return;
        }
        unsafe {
            let _ = SetTimer(Some(self.hwnd), TIMER_ANIM_IMAGE, delay_ms.max(16), None);
        }
    }

    fn show_hud_flag(&self) -> bool {
        !self.files.is_empty()
            && !self.locked
            && self.media_layout_ready()
            && (self.hud_active
                || self.dragging
                || self.slider_drag.is_some()
                || self.ctx_menu_anchor.is_some()
                || self.speed_menu_open)
    }

    fn target_hud_opacity(&self) -> f32 {
        if self.show_hud_flag() { 1.0 } else { 0.0 }
    }

    fn media_layout_ready(&self) -> bool {
        self.has_current_layout && (self.media_ready || self.did_place_first_media)
    }

    fn activate_hud(&mut self) {
        if self.locked || self.files.is_empty() {
            return;
        }
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_HUD_HIDE);
        }
        if !self.hud_active {
            if let Some(ref vp) = self.video_player {
                self.video_time = vp.current_time();
                self.last_video_time_render = Instant::now();
            }
            self.hud_active = true;
            self.hud_dirty = true;
            self.sync_ui_and_commit();
            self.update_frame_timer();
        }
    }

    fn hide_hud_soon(&mut self) {
        unsafe {
            let _ = SetTimer(Some(self.hwnd), TIMER_HUD_HIDE, HUD_HIDE_DELAY_MS, None);
        }
    }

    pub fn open_path(&mut self, path: &PathBuf) {
        match list_folder_media(path) {
            Ok(listing) if !listing.files.is_empty() => {
                self.files = listing.files;
                self.index = listing.index.min(self.files.len() - 1);
                self.load_current_media();
            }
            _ => {
                if path.is_file() {
                    self.files = vec![path.clone()];
                    self.index = 0;
                    self.load_current_media();
                }
            }
        }
    }

    pub fn begin_open_dialog(&mut self) -> bool {
        if self.modal_dialog_open {
            return false;
        }
        self.modal_dialog_open = true;
        self.close_menus();
        true
    }

    pub fn finish_open_dialog(&mut self, selected: Option<PathBuf>) {
        self.modal_dialog_open = false;
        if let Some(path) = selected {
            self.open_path(&path);
        } else {
            disable_window_border(self.hwnd);
            self.apply_hit_regions();
        }
    }

    fn refresh_folder(&mut self) {
        let Some(old_path) = self.current_path().cloned() else {
            return;
        };
        let Ok(listing) = list_folder_media(&old_path) else {
            return;
        };
        if listing.files.is_empty() {
            return;
        }
        let found = listing
            .files
            .iter()
            .position(|f| same_path(f, &old_path));
        let new_index = found
            .unwrap_or(self.index)
            .min(listing.files.len().saturating_sub(1));
        let path_changed = !same_path(&listing.files[new_index], &old_path);
        let count_changed = listing.files.len() != self.files.len() || new_index != self.index;

        self.files = listing.files;
        self.index = new_index;

        if path_changed {
            self.load_current_media();
        } else if count_changed {
            self.hud_dirty = true;
            self.sync_ui_and_commit();
        }
    }

    fn move_index(&mut self, target: MoveTarget) {
        let len = self.files.len();
        if len == 0 || self.locked {
            return;
        }
        let next = match target {
            MoveTarget::Next => (self.index + 1) % len,
            MoveTarget::Prev => (self.index + len - 1) % len,
            MoveTarget::First => 0,
            MoveTarget::Last => len - 1,
        };
        if next != self.index {
            self.index = next;
            self.load_current_media();
        }
    }

    fn unload_current_media(&mut self) {
        self.ctx.image_loader.cancel_for_window(self.hwnd);
        self.stop_anim_image_timer();
        if let Some(mut vp) = self.video_player.take() {
            vp.shutdown();
        }
        self.active_media = ActiveVisualMedia::None;
        self.renderer.clear_media();
        self.video_duration = 0.0;
        self.video_time = 0.0;
        self.video_paused = true;
        self.video_error = false;
        self.resume_video_on_visible = false;
        self.media_ready = false;
        self.has_current_layout = false;
        self.speed_menu_open = false;
        self.speed_menu_layout = None;
        self.renderer.hide_speed_menu();
    }

    fn load_current_media(&mut self) {
        self.unload_current_media();
        self.update_window_title();

        let Some(path) = self.current_path().cloned() else {
            self.natural = None;
            self.geometry = None;
            self.did_place_first_media = false;
            self.render_empty_state();
            self.apply_hit_regions();
            self.renderer.commit();
            self.update_frame_timer();
            return;
        };

        self.renderer.hide_open_button();
        let is_video = media_kind_of(&path) == MediaKind::Video;

        if let Some(cached) = self.size_cache.get(&path) {
            self.apply_new_media_size(cached, true);
        } else if is_video {
            self.apply_new_media_size(DEFAULT_VIDEO_SIZE, true);
        }

        if is_video {
            self.video_session_seq = self.video_session_seq.wrapping_add(1);
            let session_id = self.video_session_seq;
            let (rate, vol) = {
                let p = self.ctx.prefs.borrow();
                (p.playback_rate, p.volume)
            };
            self.active_media = ActiveVisualMedia::Video;
            match VideoPlayer::open(
                self.hwnd,
                &self.renderer.shared.d3d_device,
                &path,
                session_id,
                rate,
                vol,
            ) {
                Ok(vp) => {
                    self.video_player = Some(vp);
                }
                Err(_) => {
                    self.handle_video_error();
                }
            }
        } else {
            self.current_image_load_id = self.ctx.image_loader.request(self.hwnd, path);
        }

        self.hud_dirty = true;
        self.sync_ui_and_commit();
        self.update_frame_timer();
    }

    fn apply_new_media_size(&mut self, size: Size, provisional: bool) {
        let first_media = !self.did_place_first_media;
        let scale = 1.0;
        let raw_center = if first_media {
            let c = self.center_on_active_monitor();
            Point::new(c.x + self.cascade_offset.x, c.y + self.cascade_offset.y)
        } else {
            self.view.center
        };

        let area = self.active_work_area(Some(raw_center));
        let next_geometry = make_geometry_for(size, 0, area, self.canvas);
        let areas = self.logical_work_areas();
        let next_center =
            keep_view_visible_with_geometry(raw_center, scale, next_geometry, &areas, self.canvas);

        self.did_place_first_media = true;
        self.rotation = 0;
        self.target_scale = scale;
        self.zoom_anchor = None;
        self.zoom_animating = false;
        self.natural = Some(size);
        self.geometry = Some(next_geometry);
        self.view = View {
            scale,
            center: next_center,
        };
        self.has_current_layout = true;
        self.media_ready = !provisional;
        self.hud_dirty = true;
    }

    fn recompute_geometry_for_rotation(&mut self) {
        let Some(natural) = self.natural else {
            return;
        };
        let area = self.active_work_area(Some(self.view.center));
        let g = make_geometry_for(natural, self.rotation, area, self.canvas);
        let areas = self.logical_work_areas();
        let next_scale = clamp(self.target_scale, MIN_SCALE, MAX_SCALE);
        let next_center =
            keep_view_visible_with_geometry(self.view.center, next_scale, g, &areas, self.canvas);
        self.geometry = Some(g);
        self.view = View {
            scale: self.view.scale,
            center: next_center,
        };
        self.hud_dirty = true;
        self.update_media_visual_transform();
        self.sync_ui_and_commit();
    }

    /// Updates position/scale smoothly without re-rasterizing the HUD surface on every frame.
    fn set_view_safe(&mut self, next: View) {
        let safe = if let Some(g) = self.geometry {
            let areas = self.logical_work_areas();
            View {
                scale: next.scale,
                center: keep_view_visible_with_geometry(
                    next.center,
                    next.scale,
                    g,
                    &areas,
                    self.canvas,
                ),
            }
        } else {
            next
        };
        self.view = safe;
        self.update_media_visual_transform();

        // Fast zero-redraw HUD repositioning during drag/zoom (moves freely with media).
        if let (Some(ref mut hud), Some(g)) = (&mut self.hud_layout, self.geometry) {
            let half_w = hud.bounds.w * 0.5;
            let cx = self.view.center.x;
            let top_y = self.view.center.y + (g.box_size.h * self.view.scale) * 0.5 + 12.0;
            let dx = (cx - half_w) - hud.bounds.x;
            let dy = top_y - hud.bounds.y;
            if dx.abs() > 0.25 || dy.abs() > 0.25 {
                hud.translate(dx, dy);
                self.renderer.update_hud_position(hud.bounds, self.scale_factor);
                if self.speed_menu_open {
                    self.rebuild_menus();
                }
            }
        }

        if self.hud_dirty {
            self.rebuild_hud();
        }
        self.apply_hit_regions();
        self.renderer.commit();
    }

    fn desired_media_surface_size(
        &self,
        nat_w: f32,
        nat_h: f32,
        allow_upscale_to_4k: bool,
    ) -> (u32, u32) {
        let Some(g) = self.geometry else {
            return (
                (nat_w.round() as u32).clamp(1, 4096),
                (nat_h.round() as u32).clamp(1, 4096),
            );
        };
        let disp_w = (g.image.w * self.view.scale * self.scale_factor)
            .ceil()
            .max(1.0);
        let disp_h = (g.image.h * self.view.scale * self.scale_factor)
            .ceil()
            .max(1.0);
        let max_w = if allow_upscale_to_4k {
            4096.0
        } else {
            nat_w.min(4096.0)
        };
        let max_h = if allow_upscale_to_4k {
            4096.0
        } else {
            nat_h.min(4096.0)
        };

        let scale_down = (max_w / disp_w).min(max_h / disp_h).min(1.0);
        let w = ((disp_w * scale_down).round() as u32).clamp(1, 4096);
        let h = ((disp_h * scale_down).round() as u32).clamp(1, 4096);
        (w, h)
    }

    fn refresh_media_surface_resolution(&mut self) {
        let decision = match &self.active_media {
            ActiveVisualMedia::StaticImage { nat_w, nat_h } => {
                let (want_w, want_h) =
                    self.desired_media_surface_size(*nat_w as f32, *nat_h as f32, false);
                let (cur_w, cur_h) = self.renderer.media_surface_size();
                if cur_w == 0
                    || want_w as f32 > cur_w as f32 * 1.35
                    || (want_w as f32) < cur_w as f32 * 0.65
                    || want_h as f32 > cur_h as f32 * 1.35
                    || (want_h as f32) < cur_h as f32 * 0.65
                {
                    Some((false, want_w, want_h))
                } else {
                    None
                }
            }
            ActiveVisualMedia::Svg {
                nat_w,
                nat_h,
                rendered_w,
                rendered_h,
                ..
            } => {
                let (want_w, want_h) = self.desired_media_surface_size(*nat_w, *nat_h, true);
                let (rw, rh) = (*rendered_w, *rendered_h);
                if rw == 0
                    || want_w as f32 > rw as f32 * 1.35
                    || (want_w as f32) < rw as f32 * 0.65
                    || want_h as f32 > rh as f32 * 1.35
                    || (want_h as f32) < rh as f32 * 0.65
                {
                    Some((true, want_w, want_h))
                } else {
                    None
                }
            }
            _ => None,
        };

        let Some((is_svg, want_w, want_h)) = decision else {
            return;
        };

        if !is_svg {
            if self.renderer.has_source_bitmap() {
                let _ = self
                    .renderer
                    .render_bitmap_to_media_surface(want_w, want_h, true);
                self.update_media_visual_transform();
            } else if let Some(path) = self.current_path().cloned() {
                // Re-decode lazily if source bitmap was previously freed (e.g., after pin/unlock).
                self.current_image_load_id = self.ctx.image_loader.request(self.hwnd, path);
            }
        } else if let ActiveVisualMedia::Svg {
            tree,
            rendered_w,
            rendered_h,
            ..
        } = &mut self.active_media
        {
            if let Ok((w, h, bgra)) = rasterize_svg(tree, want_w, want_h) {
                *rendered_w = w;
                *rendered_h = h;
                if self.renderer.upload_image_bitmap(w, h, &bgra).is_ok() {
                    let _ = self.renderer.render_bitmap_to_media_surface(w, h, false);
                    self.update_media_visual_transform();
                }
            }
        }
    }

    fn update_media_visual_transform(&self) {
        if let Some(g) = self.geometry {
            self.renderer
                .update_media_transform(g, self.view, self.rotation, self.scale_factor);
        }
    }

    fn on_image_loaded(&mut self) {
        let Some(result) = self.ctx.image_loader.take_completed(self.hwnd) else {
            return;
        };
        if result.load_id != self.current_image_load_id {
            return;
        }
        let Some(cur_path) = self.current_path() else {
            return;
        };
        if !same_path(&result.path, cur_path) {
            return;
        }

        let already_laid_out_for_zoom = self.media_ready && self.has_current_layout;

        match result.outcome {
            Ok(loaded) => {
                let (nw, nh) = loaded.natural_size();
                let size = Size::new(nw, nh);
                self.size_cache.insert(&result.path, size);
                if !already_laid_out_for_zoom {
                    self.apply_new_media_size(size, false);
                }

                match loaded {
                    LoadedImage::Static {
                        width,
                        height,
                        bgra,
                    } => {
                        if self.renderer.upload_image_bitmap(width, height, &bgra).is_ok() {
                            let (surf_w, surf_h) =
                                self.desired_media_surface_size(width as f32, height as f32, false);
                            let keep_for_zoom = !self.locked && (surf_w < width || surf_h < height);
                            let _ = self.renderer.render_bitmap_to_media_surface(
                                surf_w,
                                surf_h,
                                keep_for_zoom,
                            );
                            self.active_media = ActiveVisualMedia::StaticImage {
                                nat_w: width,
                                nat_h: height,
                            };
                        }
                    }
                    LoadedImage::Animated { frames, .. } => {
                        if let Some(first) = frames.first() {
                            let fw = first.width;
                            let fh = first.height;
                            let delay = first.delay_ms;
                            if self
                                .renderer
                                .upload_image_bitmap(fw, fh, &first.bgra)
                                .is_ok()
                            {
                                let _ = self
                                    .renderer
                                    .render_bitmap_to_media_surface(fw, fh, true);
                            }
                            self.active_media = ActiveVisualMedia::AnimatedImage {
                                frames,
                                frame_index: 0,
                            };
                            self.schedule_anim_image_timer(delay);
                        }
                    }
                    LoadedImage::Svg {
                        natural_w,
                        natural_h,
                        tree,
                    } => {
                        let (want_w, want_h) =
                            self.desired_media_surface_size(natural_w, natural_h, true);
                        if let Ok((w, h, bgra)) = rasterize_svg(&tree, want_w, want_h) {
                            if self.renderer.upload_image_bitmap(w, h, &bgra).is_ok() {
                                let _ = self.renderer.render_bitmap_to_media_surface(w, h, false);
                            }
                            self.active_media = ActiveVisualMedia::Svg {
                                tree,
                                nat_w: natural_w,
                                nat_h: natural_h,
                                rendered_w: w,
                                rendered_h: h,
                            };
                        }
                    }
                }

                self.update_media_visual_transform();
                self.sync_ui_and_commit();
                self.update_frame_timer();
            }
            Err(_) => {
                let fallback = Size::new(420.0, 140.0);
                self.apply_new_media_size(fallback, false);
                let _ = self.renderer.render_video_error(
                    self.ctx.strings.err_image_failed,
                    420,
                    140,
                    self.scale_factor,
                );
                self.update_media_visual_transform();
                self.sync_ui_and_commit();
            }
        }
    }

    fn advance_animated_image(&mut self) {
        let ActiveVisualMedia::AnimatedImage {
            frames,
            frame_index,
        } = &mut self.active_media
        else {
            return;
        };
        if frames.len() <= 1 {
            return;
        }
        *frame_index = (*frame_index + 1) % frames.len();
        let frame = &frames[*frame_index];
        let delay = frame.delay_ms;
        if self
            .renderer
            .upload_image_bitmap(frame.width, frame.height, &frame.bgra)
            .is_ok()
        {
            let _ = self
                .renderer
                .render_bitmap_to_media_surface(frame.width, frame.height, true);
            self.renderer.commit();
        }
        self.schedule_anim_image_timer(delay);
    }

    fn on_video_event(&mut self, event: i32, session_id: u32) {
        let Some(ref vp) = self.video_player else {
            return;
        };
        if vp.session_id() != session_id {
            return;
        }

        if event == MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA.0 {
            let (vw, vh) = vp
                .native_size()
                .unwrap_or((DEFAULT_VIDEO_SIZE.w as u32, DEFAULT_VIDEO_SIZE.h as u32));
            let size = Size::new(vw as f32, vh as f32);
            if let Some(path) = self.current_path().cloned() {
                self.size_cache.insert(&path, size);
            }
            let (rate, vol) = {
                let p = self.ctx.prefs.borrow();
                (p.playback_rate, p.volume)
            };
            vp.set_playback_rate(rate);
            vp.set_volume(vol);
            if !self.minimized {
                vp.play();
            }
            self.video_duration = vp.duration();
            self.video_time = vp.current_time();
            self.video_paused = vp.is_paused();
            self.apply_new_media_size(size, false);

            if let Some(ref mut vp_mut) = self.video_player {
                if let Ok(sc) = vp_mut.ensure_swap_chain(
                    &self.renderer.shared.d3d_device,
                    &self.renderer.shared.dxgi_factory,
                    vw,
                    vh,
                ) {
                    let sc_clone = sc.clone();
                    let (sw, sh) = vp_mut.swap_chain_size();
                    let _ = self.renderer.attach_video_swap_chain(&sc_clone, sw, sh);
                    let _ = vp_mut.tick_frame(true);
                }
            }
            self.update_media_visual_transform();
            self.hud_dirty = true;
            self.sync_ui_and_commit();
            self.update_frame_timer();
        } else if event == MF_MEDIA_ENGINE_EVENT_FIRSTFRAMEREADY.0
            || event == MF_MEDIA_ENGINE_EVENT_CANPLAY.0
            || event == MF_MEDIA_ENGINE_EVENT_SEEKED.0
        {
            if let Some(ref mut vp_mut) = self.video_player {
                if vp_mut.swap_chain().is_none() {
                    let (vw, vh) = vp_mut
                        .native_size()
                        .unwrap_or((DEFAULT_VIDEO_SIZE.w as u32, DEFAULT_VIDEO_SIZE.h as u32));
                    if let Ok(sc) = vp_mut.ensure_swap_chain(
                        &self.renderer.shared.d3d_device,
                        &self.renderer.shared.dxgi_factory,
                        vw,
                        vh,
                    ) {
                        let sc_clone = sc.clone();
                        let (sw, sh) = vp_mut.swap_chain_size();
                        let _ = self.renderer.attach_video_swap_chain(&sc_clone, sw, sh);
                    }
                }
                let _ = vp_mut.tick_frame(true);
            }
            self.update_media_visual_transform();
            self.renderer.commit();
            self.update_frame_timer();
        } else if event == MF_MEDIA_ENGINE_EVENT_DURATIONCHANGE.0 {
            self.video_duration = vp.duration();
            self.hud_dirty = true;
            self.sync_ui_and_commit();
        } else if event == MF_MEDIA_ENGINE_EVENT_PLAY.0 || event == MF_MEDIA_ENGINE_EVENT_PLAYING.0 {
            self.video_paused = false;
            self.hud_dirty = true;
            self.sync_ui_and_commit();
            self.update_frame_timer();
        } else if event == MF_MEDIA_ENGINE_EVENT_PAUSE.0 || event == MF_MEDIA_ENGINE_EVENT_ENDED.0 {
            self.video_paused = vp.is_paused();
            self.hud_dirty = true;
            self.sync_ui_and_commit();
            self.update_frame_timer();
        } else if event == MF_MEDIA_ENGINE_EVENT_TIMEUPDATE.0 {
            if self.show_hud_flag()
                && self.last_video_time_render.elapsed().as_millis() >= VIDEO_TIME_UPDATE_INTERVAL_MS
            {
                self.last_video_time_render = Instant::now();
                self.video_time = vp.current_time();
                self.hud_dirty = true;
                self.sync_ui_and_commit();
            }
        } else if event == MF_MEDIA_ENGINE_EVENT_ERROR.0 {
            self.handle_video_error();
        }
    }

    fn handle_video_error(&mut self) {
        self.video_error = true;
        self.video_paused = true;
        if let Some(mut vp) = self.video_player.take() {
            vp.shutdown();
        }
        let err_size = Size::new(460.0, 140.0);
        self.apply_new_media_size(err_size, false);
        let _ = self.renderer.render_video_error(
            self.ctx.strings.err_video_unsupported,
            460,
            140,
            self.scale_factor,
        );
        self.update_media_visual_transform();
        self.hud_dirty = true;
        self.sync_ui_and_commit();
        self.update_frame_timer();
    }

    fn toggle_video_play(&mut self) {
        let Some(ref vp) = self.video_player else {
            return;
        };
        if vp.is_paused() {
            vp.play();
            self.video_paused = false;
        } else {
            vp.pause();
            self.video_paused = true;
        }
        self.hud_dirty = true;
        self.sync_ui_and_commit();
        self.update_frame_timer();
    }

    fn seek_video(&mut self, seconds: f64) {
        let Some(ref mut vp) = self.video_player else {
            return;
        };
        vp.seek(seconds);
        self.video_time = vp.current_time();
        let _ = vp.tick_frame(true);
        self.hud_dirty = true;
        self.sync_ui_and_commit();
    }

    fn set_playback_rate(&mut self, rate: f64) {
        let next = if is_supported_playback_rate(rate) {
            rate
        } else {
            1.0
        };
        {
            let mut prefs = self.ctx.prefs.borrow_mut();
            prefs.playback_rate = next;
            save_preferences(&prefs);
        }
        if let Some(ref vp) = self.video_player {
            vp.set_playback_rate(next);
        }
        self.speed_menu_open = false;
        self.speed_menu_layout = None;
        self.renderer.hide_speed_menu();
        self.hud_dirty = true;
        self.sync_ui_and_commit();
    }

    fn set_video_volume(&mut self, volume: f64) {
        let next = volume.clamp(0.0, 1.0);
        {
            let mut prefs = self.ctx.prefs.borrow_mut();
            prefs.volume = next;
            save_preferences(&prefs);
        }
        if let Some(ref vp) = self.video_player {
            vp.set_volume(next);
        }
        self.hud_dirty = true;
        self.sync_ui_and_commit();
    }

    fn zoom_by(&mut self, factor: f32, cursor: Option<Point>) {
        if self.locked || self.geometry.is_none() {
            return;
        }
        let point = cursor.unwrap_or(self.view.center);
        self.zoom_anchor = Some(ZoomAnchor {
            cursor: point,
            image_point: Point::new(
                (point.x - self.view.center.x) / self.view.scale,
                (point.y - self.view.center.y) / self.view.scale,
            ),
        });
        self.target_scale = clamp(self.target_scale * factor, MIN_SCALE, MAX_SCALE);
        self.zoom_animating = true;
        self.update_frame_timer();
    }

    fn reset_view(&mut self) {
        if self.locked || self.natural.is_none() {
            return;
        }
        self.rotation = 0;
        let natural = self.natural.unwrap();
        let center = self.center_on_active_monitor();
        let area = self.active_work_area(Some(center));
        let g = make_geometry_for(natural, 0, area, self.canvas);
        let areas = self.logical_work_areas();
        let safe_center = keep_view_visible_with_geometry(center, 1.0, g, &areas, self.canvas);

        self.geometry = Some(g);
        self.target_scale = 1.0;
        self.zoom_anchor = None;
        self.zoom_animating = false;
        self.view = View {
            scale: 1.0,
            center: safe_center,
        };
        self.refresh_media_surface_resolution();
        self.update_media_visual_transform();
        self.hud_dirty = true;
        self.sync_ui_and_commit();
        self.update_frame_timer();
    }

    fn toggle_lock(&mut self) {
        let next = !self.locked;
        self.close_menus();

        if next {
            self.remember_current_monitor();
            if let Some(g) = self.geometry {
                let media_rect = media_rect_for(g, self.view);
                self.overlay_snapshot = Some(OverlaySnapshot {
                    virtual_rect: self.virtual_rect,
                    work_areas: self.work_areas.clone(),
                    canvas: self.canvas,
                    view: self.view,
                });

                let active_mon_size = self
                    .active_work_area(Some(self.view.center))
                    .map(|a| Size::new(a.w, a.h))
                    .unwrap_or(self.canvas);
                let layout = compute_compact_lock_layout(
                    media_rect,
                    self.virtual_rect,
                    active_mon_size,
                    self.view,
                    self.scale_factor,
                );
                self.virtual_rect = layout.native_rect;
                self.canvas = layout.compact_canvas;
                self.view = layout.compact_view;

                set_window_bounds_clean(
                    self.hwnd,
                    layout.native_rect.x.round() as i32,
                    layout.native_rect.y.round() as i32,
                    layout.native_rect.w.round() as i32,
                    layout.native_rect.h.round() as i32,
                    true,
                );
            } else {
                set_window_topmost_clean(self.hwnd, true);
            }

            // Free any offscreen full-res bitmap while pinned to keep RAM minimal.
            if matches!(self.active_media, ActiveVisualMedia::StaticImage { .. }) {
                self.renderer.release_source_bitmap();
            }

            self.dragging = false;
            self.slider_drag = None;
            self.hud_active = false;
            self.hud_opacity = 0.0;
            self.locked = true;
            self.renderer.hide_hud();
            self.hud_layout = None;
            self.update_media_visual_transform();
            self.apply_hit_regions();
            self.renderer.commit();
            self.renderer.shared.trim_memory();
            self.update_frame_timer();
            return;
        }

        self.locked = false;
        if let Some(snapshot) = self.overlay_snapshot.take() {
            self.virtual_rect = snapshot.virtual_rect;
            self.work_areas = snapshot.work_areas;
            self.canvas = snapshot.canvas;
            self.view = snapshot.view;
            set_window_bounds_clean(
                self.hwnd,
                snapshot.virtual_rect.x.round() as i32,
                snapshot.virtual_rect.y.round() as i32,
                snapshot.virtual_rect.w.round() as i32,
                snapshot.virtual_rect.h.round() as i32,
                false,
            );
        } else {
            set_window_topmost_clean(self.hwnd, false);
        }

        self.hud_dirty = true;
        self.update_media_visual_transform();
        self.sync_ui_and_commit();
        self.update_frame_timer();
    }

    fn close_menus(&mut self) {
        let mut changed = false;
        if self.ctx_menu_anchor.is_some() {
            self.ctx_menu_anchor = None;
            self.ctx_menu_layout = None;
            self.renderer.hide_context_menu();
            changed = true;
        }
        if self.speed_menu_open {
            self.speed_menu_open = false;
            self.speed_menu_layout = None;
            self.renderer.hide_speed_menu();
            changed = true;
        }
        if changed {
            self.apply_hit_regions();
            self.renderer.commit();
            self.update_frame_timer();
        }
    }

    fn on_frame_timer(&mut self) {
        let now = Instant::now();
        let dt = (now - self.last_frame_tick).as_secs_f32().clamp(0.001, 0.05);
        self.last_frame_tick = now;

        let mut need_commit = false;

        if self.zoom_animating {
            let target = clamp(self.target_scale, MIN_SCALE, MAX_SCALE);
            let diff = target - self.view.scale;
            let step = 1.0 - (1.0 - ZOOM_SMOOTHING).powf(dt * 60.0);
            let next_scale = if diff.abs() < ZOOM_EPS {
                target
            } else {
                self.view.scale + diff * step
            };

            let next_center = if let Some(anchor) = self.zoom_anchor {
                Point::new(
                    anchor.cursor.x - anchor.image_point.x * next_scale,
                    anchor.cursor.y - anchor.image_point.y * next_scale,
                )
            } else {
                self.view.center
            };

            if (target - next_scale).abs() < ZOOM_EPS {
                self.zoom_animating = false;
                self.zoom_anchor = None;
                self.set_view_safe(View {
                    scale: target,
                    center: next_center,
                });
                self.refresh_media_surface_resolution();
            } else {
                self.set_view_safe(View {
                    scale: next_scale,
                    center: next_center,
                });
            }
            need_commit = true;
        }

        let target_op = self.target_hud_opacity();
        if (self.hud_opacity - target_op).abs() > 0.01 {
            let speed = dt / 0.16;
            if self.hud_opacity < target_op {
                self.hud_opacity = (self.hud_opacity + speed).min(target_op);
            } else {
                self.hud_opacity = (self.hud_opacity - speed).max(target_op);
            }
            if self.hud_opacity <= 0.01 && target_op == 0.0 {
                self.hud_opacity = 0.0;
                self.renderer.hide_hud();
                self.hud_layout = None;
                self.apply_hit_regions();
            } else if self.hud_layout.is_none() {
                self.hud_dirty = true;
                self.rebuild_hud();
                self.apply_hit_regions();
            } else {
                self.renderer.set_hud_opacity(self.hud_opacity);
            }
            need_commit = true;
        }

        let hud_visible = self.show_hud_flag();
        let mut updated_video_time = None;
        if let Some(ref mut vp) = self.video_player {
            if !self.video_paused && !self.minimized && !self.video_error {
                if let Ok(true) = vp.tick_frame(false) {
                    need_commit = true;
                }
                if hud_visible
                    && self.last_video_time_render.elapsed().as_millis()
                        >= VIDEO_TIME_UPDATE_INTERVAL_MS
                {
                    self.last_video_time_render = Instant::now();
                    updated_video_time = Some(vp.current_time());
                }
            }
        }
        if let Some(t) = updated_video_time {
            self.video_time = t;
            self.hud_dirty = true;
            self.rebuild_hud();
            need_commit = true;
        }

        if need_commit {
            self.renderer.commit();
        }
        self.update_frame_timer();
    }

    fn render_empty_state(&mut self) {
        let area = self.active_work_area(Some(self.view.center));
        let rect = open_button_rect(area, self.canvas);
        let hovered = self.hover == HoverTarget::OpenButton;
        let _ = self.renderer.render_open_button(
            rect,
            hovered,
            self.ctx.strings.open_button,
            self.scale_factor,
        );
    }

    fn rebuild_hud(&mut self) {
        let show = self.show_hud_flag() || self.hud_opacity > 0.01;
        if !show || self.locked || self.files.is_empty() {
            if self.hud_layout.is_some() {
                self.hud_layout = None;
                self.renderer.hide_hud();
            }
            self.hud_dirty = false;
            return;
        }

        let Some(g) = self.geometry else {
            return;
        };
        let Some(path) = self.current_path() else {
            return;
        };
        let file_name = basename(path);
        let (rate, vol) = {
            let p = self.ctx.prefs.borrow();
            (p.playback_rate, p.volume)
        };
        let clamp_area = self.ui_clamp_area(Some(self.view.center));
        let hud = compute_hud_layout(
            g,
            self.view,
            clamp_area,
            self.index,
            self.files.len(),
            &file_name,
            self.is_video(),
            self.video_time,
            self.video_duration,
            rate,
            vol,
            self.ctx.strings,
        );
        let _ = self.renderer.render_hud(
            &hud,
            self.video_paused,
            self.hover,
            self.hud_opacity
                .max(if self.show_hud_flag() { 0.05 } else { 0.0 }),
            self.scale_factor,
        );
        self.hud_layout = Some(hud);
        self.hud_dirty = false;
    }

    fn rebuild_menus(&mut self) {
        if self.speed_menu_open {
            if let Some(speed_btn) = self
                .hud_layout
                .as_ref()
                .and_then(|h| h.video.as_ref())
                .map(|v| v.speed_btn)
            {
                let rate = self.ctx.prefs.borrow().playback_rate;
                let clamp_area = self.ui_clamp_area(Some(self.view.center));
                let layout = compute_speed_menu_layout(speed_btn, clamp_area);
                let _ = self.renderer.render_speed_menu(
                    &layout,
                    rate,
                    self.hover,
                    self.scale_factor,
                );
                self.speed_menu_layout = Some(layout);
            } else {
                self.speed_menu_open = false;
                self.speed_menu_layout = None;
                self.renderer.hide_speed_menu();
            }
        }

        if let Some(anchor) = self.ctx_menu_anchor {
            let clamp_area = self.ui_clamp_area(Some(anchor));
            let layout = compute_context_menu_layout(
                anchor,
                clamp_area,
                self.locked,
                self.is_video() && self.video_player.is_some(),
                self.video_paused,
                self.ctx.strings,
            );
            let _ = self
                .renderer
                .render_context_menu(&layout, self.hover, self.scale_factor);
            self.ctx_menu_layout = Some(layout);
        }
    }

    fn apply_hit_regions(&self) {
        let sf = self.scale_factor;
        let canvas_rect = Rect::new(0.0, 0.0, self.canvas.w, self.canvas.h);
        let mut regions = Vec::with_capacity(4);

        if self.files.is_empty() {
            let area = self.active_work_area(Some(self.view.center));
            let btn = open_button_rect(area, self.canvas);
            if let Some(clipped) = intersect_rects(btn, canvas_rect) {
                regions.push(HitRegion::from_logical(clipped, sf, OPEN_BUTTON_RADIUS));
            }
        } else if let Some(g) = self.geometry {
            let media_r = media_rect_for(g, self.view);
            if let Some(clipped) = intersect_rects(media_r, canvas_rect) {
                regions.push(HitRegion::from_logical(clipped, sf, 0.0));
            }
        }

        if let Some(ref hud) = self.hud_layout {
            if self.show_hud_flag() || self.hud_opacity > 0.05 {
                if let Some(clipped) = intersect_rects(hud.bounds, canvas_rect) {
                    regions.push(HitRegion::from_logical(clipped, sf, HUD_RADIUS));
                }
            }
        }

        if let Some(ref speed) = self.speed_menu_layout {
            if let Some(clipped) = intersect_rects(speed.bounds, canvas_rect) {
                regions.push(HitRegion::from_logical(clipped, sf, SPEED_POPUP_RADIUS));
            }
        }

        if let Some(ref menu) = self.ctx_menu_layout {
            if let Some(play_btn) = menu.play_pause_btn {
                if let Some(clipped) = intersect_rects(play_btn, canvas_rect) {
                    regions.push(HitRegion::from_logical(clipped, sf, CTX_MENU_RADIUS));
                }
            }
            if let Some(clipped) = intersect_rects(menu.lock_btn, canvas_rect) {
                regions.push(HitRegion::from_logical(clipped, sf, CTX_MENU_RADIUS));
            }
            if let Some(clipped) = intersect_rects(menu.close_btn, canvas_rect) {
                regions.push(HitRegion::from_logical(clipped, sf, CTX_MENU_RADIUS));
            }
        }

        set_window_hit_regions(self.hwnd, &regions);
    }

    fn sync_ui_and_commit(&mut self) {
        if self.files.is_empty() {
            self.render_empty_state();
        }
        if self.hud_dirty {
            self.rebuild_hud();
        }
        self.rebuild_menus();
        self.apply_hit_regions();
        self.renderer.commit();
    }

    fn logical_point_from_lparam(&self, lparam: LPARAM) -> Point {
        let raw_x = (lparam.0 & 0xFFFF) as i16 as f32;
        let raw_y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
        Point::new(raw_x / self.scale_factor, raw_y / self.scale_factor)
    }

    fn hit_test(&self, p: Point) -> HoverTarget {
        if let Some(ref menu) = self.ctx_menu_layout {
            if let Some(play_btn) = menu.play_pause_btn {
                if play_btn.contains(p) {
                    return HoverTarget::CtxPlayPause;
                }
            }
            if menu.lock_btn.contains(p) {
                return HoverTarget::CtxLock;
            }
            if menu.close_btn.contains(p) {
                return HoverTarget::CtxClose;
            }
        }

        if let Some(ref speed) = self.speed_menu_layout {
            for (idx, (rect, _, _)) in speed.items.iter().enumerate() {
                if rect.contains(p) {
                    return HoverTarget::SpeedOption(idx);
                }
            }
        }

        if let Some(ref hud) = self.hud_layout {
            if self.show_hud_flag() || self.hud_opacity > 0.05 {
                let target = hit_test_hud(hud, p);
                if target != HoverTarget::None {
                    return target;
                }
            }
        }

        if self.files.is_empty() {
            let area = self.active_work_area(Some(self.view.center));
            if open_button_rect(area, self.canvas).contains(p) {
                return HoverTarget::OpenButton;
            }
        }

        HoverTarget::None
    }

    fn on_mouse_move(&mut self, p: Point) {
        if !self.mouse_tracked {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            unsafe {
                let _ = TrackMouseEvent(&mut tme);
            }
            self.mouse_tracked = true;
        }

        self.activate_hud();

        if let Some(slider) = self.slider_drag {
            if let Some(ref v) = self.hud_layout.as_ref().and_then(|h| h.video.as_ref()) {
                match slider {
                    SliderDrag::Seek => {
                        if self.video_duration > 0.0 {
                            let r = slider_ratio(v.seek_track, p.x);
                            self.seek_video(r as f64 * self.video_duration);
                        }
                    }
                    SliderDrag::Volume => {
                        let r = slider_ratio(v.volume_track, p.x);
                        self.set_video_volume(r as f64);
                    }
                }
            }
            return;
        }

        if self.dragging {
            let dx = p.x - self.drag_last_client.x;
            let dy = p.y - self.drag_last_client.y;
            self.drag_last_client = p;
            let next_center = Point::new(self.view.center.x + dx, self.view.center.y + dy);
            self.set_view_safe(View {
                scale: self.view.scale,
                center: next_center,
            });
            return;
        }

        let next_hover = self.hit_test(p);
        if next_hover != self.hover {
            self.hover = next_hover;
            if self.files.is_empty() {
                self.render_empty_state();
            }
            self.hud_dirty = true;
            self.sync_ui_and_commit();
        }
    }

    fn on_lbutton_down(&mut self, p: Point) -> DeferredAction {
        self.activate_hud();

        if let Some(ref menu) = self.ctx_menu_layout {
            if menu.play_pause_btn.map_or(false, |r| r.contains(p)) {
                self.close_menus();
                self.toggle_video_play();
                return DeferredAction::None;
            }
            if menu.lock_btn.contains(p) {
                self.toggle_lock();
                return DeferredAction::None;
            }
            if menu.close_btn.contains(p) {
                self.close_menus();
                return DeferredAction::CloseWindow;
            }
            self.close_menus();
        }

        if let Some(ref speed) = self.speed_menu_layout.clone() {
            for (rect, rate, _) in &speed.items {
                if rect.contains(p) {
                    self.set_playback_rate(*rate);
                    return DeferredAction::None;
                }
            }
            self.speed_menu_open = false;
            self.speed_menu_layout = None;
            self.renderer.hide_speed_menu();
            self.apply_hit_regions();
            self.renderer.commit();
        }

        if self.files.is_empty() {
            let area = self.active_work_area(Some(self.view.center));
            if open_button_rect(area, self.canvas).contains(p) {
                return DeferredAction::OpenFileDialog;
            }
            return DeferredAction::None;
        }

        if self.locked {
            return DeferredAction::None;
        }

        if let Some(hud) = self.hud_layout.clone() {
            if hud.bounds.contains(p) {
                match hit_test_hud(&hud, p) {
                    HoverTarget::HudPrev => self.move_index(MoveTarget::Prev),
                    HoverTarget::HudNext => self.move_index(MoveTarget::Next),
                    HoverTarget::HudPlayPause => self.toggle_video_play(),
                    HoverTarget::HudSeek => {
                        if let Some(ref v) = hud.video {
                            if self.video_duration > 0.0 {
                                self.slider_drag = Some(SliderDrag::Seek);
                                unsafe {
                                    SetCapture(self.hwnd);
                                }
                                let r = slider_ratio(v.seek_track, p.x);
                                self.seek_video(r as f64 * self.video_duration);
                            }
                        }
                    }
                    HoverTarget::HudSpeed => {
                        self.speed_menu_open = !self.speed_menu_open;
                        if !self.speed_menu_open {
                            self.speed_menu_layout = None;
                            self.renderer.hide_speed_menu();
                        }
                        self.sync_ui_and_commit();
                    }
                    HoverTarget::HudVolume => {
                        if let Some(ref v) = hud.video {
                            self.slider_drag = Some(SliderDrag::Volume);
                            unsafe {
                                SetCapture(self.hwnd);
                            }
                            let r = slider_ratio(v.volume_track, p.x);
                            self.set_video_volume(r as f64);
                        }
                    }
                    _ => {}
                }
                return DeferredAction::None;
            }
        }

        self.dragging = true;
        self.drag_last_client = p;
        unsafe {
            SetCapture(self.hwnd);
        }
        DeferredAction::None
    }

    fn stop_drag(&mut self) {
        if self.dragging || self.slider_drag.is_some() {
            let was_dragging = self.dragging;
            self.dragging = false;
            self.slider_drag = None;
            unsafe {
                let _ = ReleaseCapture();
            }
            if was_dragging {
                self.remember_current_monitor();
            }
            self.hide_hud_soon();
        }
    }

    fn on_rbutton_up(&mut self, p: Point) {
        self.activate_hud();
        self.stop_drag();
        self.speed_menu_open = false;
        self.speed_menu_layout = None;
        self.renderer.hide_speed_menu();

        self.ctx_menu_anchor = Some(p);
        self.hover = self.hit_test(p);
        self.sync_ui_and_commit();
        self.update_frame_timer();
    }

    fn on_mouse_wheel(&mut self, wparam: WPARAM, lparam: LPARAM) {
        self.activate_hud();
        if self.locked {
            return;
        }
        let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as f32;
        if delta == 0.0 {
            return;
        }

        let ctrl = is_key_down(VK_CONTROL.0);
        if !ctrl {
            if !self.dragging {
                if delta > 0.0 {
                    self.move_index(MoveTarget::Prev);
                } else {
                    self.move_index(MoveTarget::Next);
                }
            }
            return;
        }

        let screen_x = (lparam.0 & 0xFFFF) as i16 as f32;
        let screen_y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
        let cursor = Point::new(
            (screen_x - self.virtual_rect.x) / self.scale_factor,
            (screen_y - self.virtual_rect.y) / self.scale_factor,
        );
        let factor = ((delta / 120.0) * 100.0 * WHEEL_ZOOM_SPEED).exp();
        self.zoom_by(factor, Some(cursor));
    }

    fn on_key_down(&mut self, vk: u16) {
        let ctrl = is_key_down(VK_CONTROL.0);
        let alt = is_key_down(VK_MENU.0) || is_key_down(VK_LMENU.0) || is_key_down(VK_RMENU.0);
        let shift = is_key_down(VK_SHIFT.0);
        let win_key = is_key_down(VK_LWIN.0) || is_key_down(VK_RWIN.0);

        if vk == VK_ESCAPE.0 {
            self.close_menus();
            self.stop_drag();
            return;
        }

        // Allow Spacebar play/pause on videos even when pinned always-on-top.
        if vk == VK_SPACE.0 && self.is_video() && !ctrl && !alt && !shift && !win_key {
            self.toggle_video_play();
            return;
        }

        if self.locked || alt || shift || win_key {
            return;
        }

        let is_zoom_key = matches!(
            vk,
            x if x == VK_OEM_PLUS.0
                || x == VK_ADD.0
                || x == VK_OEM_MINUS.0
                || x == VK_SUBTRACT.0
                || x == b'0' as u16
                || x == VK_NUMPAD0.0
        );
        if ctrl && !is_zoom_key {
            return;
        }

        if vk == VK_RIGHT.0 {
            self.move_index(MoveTarget::Next);
        } else if vk == VK_LEFT.0 {
            self.move_index(MoveTarget::Prev);
        } else if vk == VK_HOME.0 {
            self.move_index(MoveTarget::First);
        } else if vk == VK_END.0 {
            self.move_index(MoveTarget::Last);
        } else if vk == b'R' as u16 {
            self.rotation = (self.rotation + 90) % 360;
            self.recompute_geometry_for_rotation();
        } else if vk == VK_OEM_PLUS.0 || vk == VK_ADD.0 {
            self.zoom_by(1.14, None);
        } else if vk == VK_OEM_MINUS.0 || vk == VK_SUBTRACT.0 {
            self.zoom_by(1.0 / 1.14, None);
        } else if vk == b'0' as u16 || vk == VK_NUMPAD0.0 {
            self.reset_view();
        } else if vk == VK_SPACE.0 && self.is_video() {
            self.toggle_video_play();
        }
    }

    fn on_set_cursor(&self) -> LRESULT {
        let cursor_id = if self.dragging {
            IDC_SIZEALL
        } else if self.hover != HoverTarget::None {
            IDC_HAND
        } else if self.locked {
            IDC_ARROW
        } else if self.has_current_layout {
            IDC_SIZEALL
        } else {
            IDC_ARROW
        };
        unsafe {
            if let Ok(cur) = LoadCursorW(None, cursor_id) {
                SetCursor(Some(cur));
            }
        }
        LRESULT(1)
    }

    pub fn handle_message(
        &mut self,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Option<(LRESULT, DeferredAction)> {
        match msg {
            WM_MOUSEMOVE => {
                let p = self.logical_point_from_lparam(lparam);
                self.on_mouse_move(p);
                Some((LRESULT(0), DeferredAction::None))
            }
            WM_MOUSELEAVE => {
                self.mouse_tracked = false;
                if self.hover != HoverTarget::None {
                    self.hover = HoverTarget::None;
                    if self.files.is_empty() {
                        self.render_empty_state();
                    }
                    self.hud_dirty = true;
                    self.sync_ui_and_commit();
                }
                if !self.dragging && self.slider_drag.is_none() {
                    self.hide_hud_soon();
                }
                Some((LRESULT(0), DeferredAction::None))
            }
            WM_LBUTTONDOWN => {
                let p = self.logical_point_from_lparam(lparam);
                let action = self.on_lbutton_down(p);
                Some((LRESULT(0), action))
            }
            WM_LBUTTONUP => {
                self.stop_drag();
                Some((LRESULT(0), DeferredAction::None))
            }
            WM_CAPTURECHANGED => {
                if self.dragging || self.slider_drag.is_some() {
                    self.dragging = false;
                    self.slider_drag = None;
                    self.hide_hud_soon();
                }
                Some((LRESULT(0), DeferredAction::None))
            }
            WM_RBUTTONUP => {
                let p = self.logical_point_from_lparam(lparam);
                self.on_rbutton_up(p);
                Some((LRESULT(0), DeferredAction::None))
            }
            WM_MOUSEWHEEL => {
                self.on_mouse_wheel(wparam, lparam);
                Some((LRESULT(0), DeferredAction::None))
            }
            WM_KEYDOWN => {
                self.on_key_down((wparam.0 & 0xFFFF) as u16);
                Some((LRESULT(0), DeferredAction::None))
            }
            WM_SETCURSOR => {
                if (lparam.0 & 0xFFFF) as u32 == 1 {
                    Some((self.on_set_cursor(), DeferredAction::None))
                } else {
                    None
                }
            }
            WM_TIMER => {
                match wparam.0 {
                    TIMER_FRAME => self.on_frame_timer(),
                    TIMER_HUD_HIDE => {
                        unsafe {
                            let _ = KillTimer(Some(self.hwnd), TIMER_HUD_HIDE);
                        }
                        if !self.dragging && self.slider_drag.is_none() {
                            self.hud_active = false;
                            self.update_frame_timer();
                        }
                    }
                    TIMER_ANIM_IMAGE => {
                        unsafe {
                            let _ = KillTimer(Some(self.hwnd), TIMER_ANIM_IMAGE);
                        }
                        self.advance_animated_image();
                    }
                    TIMER_BORDER_RECHECK => {
                        unsafe {
                            let _ = KillTimer(Some(self.hwnd), TIMER_BORDER_RECHECK);
                        }
                        disable_window_border(self.hwnd);
                        self.apply_hit_regions();
                    }
                    _ => {}
                }
                Some((LRESULT(0), DeferredAction::None))
            }
            WM_APP_IMAGE_LOADED => {
                self.on_image_loaded();
                Some((LRESULT(0), DeferredAction::None))
            }
            WM_APP_VIDEO_EVENT => {
                self.on_video_event(wparam.0 as i32, lparam.0 as u32);
                Some((LRESULT(0), DeferredAction::None))
            }
            WM_DROPFILES => {
                let hdrop = HDROP(wparam.0 as *mut _);
                let mut extra = Vec::new();
                if !self.locked {
                    let mut paths = extract_dropped_media_files(hdrop);
                    if !paths.is_empty() {
                        let first = paths.remove(0);
                        self.open_path(&first);
                        extra = paths;
                    }
                }
                unsafe {
                    DragFinish(hdrop);
                }
                let action = if extra.is_empty() {
                    DeferredAction::None
                } else {
                    DeferredAction::OpenAdditionalFiles(extra)
                };
                Some((LRESULT(0), action))
            }
            WM_ACTIVATE => {
                let state = (wparam.0 & 0xFFFF) as u32;
                if state == WA_INACTIVE {
                    self.stop_drag();
                    self.close_menus();
                } else {
                    self.remember_current_monitor();
                    disable_window_border(self.hwnd);
                    self.refresh_folder();
                    self.apply_hit_regions();
                    self.schedule_border_recheck();
                }
                Some((LRESULT(0), DeferredAction::None))
            }
            WM_SETFOCUS => {
                disable_window_border(self.hwnd);
                self.refresh_folder();
                self.apply_hit_regions();
                Some((LRESULT(0), DeferredAction::None))
            }
            WM_SIZE => {
                let kind = wparam.0 as u32;
                if kind == SIZE_MINIMIZED {
                    self.minimized = true;
                    self.stop_anim_image_timer();
                    if let Some(ref vp) = self.video_player {
                        self.resume_video_on_visible = !vp.is_paused();
                        if !vp.is_paused() {
                            vp.pause();
                            self.video_paused = true;
                        }
                    }
                    self.update_frame_timer();
                    self.renderer.shared.trim_memory();
                } else if kind == SIZE_RESTORED && self.minimized {
                    self.minimized = false;
                    disable_window_border(self.hwnd);
                    self.refresh_folder();
                    if self.resume_video_on_visible {
                        self.resume_video_on_visible = false;
                        if let Some(ref vp) = self.video_player {
                            vp.play();
                            self.video_paused = false;
                        }
                    }
                    if let ActiveVisualMedia::AnimatedImage {
                        frames,
                        frame_index,
                    } = &self.active_media
                    {
                        if let Some(f) = frames.get(*frame_index) {
                            self.schedule_anim_image_timer(f.delay_ms);
                        }
                    }
                    self.apply_hit_regions();
                    self.schedule_border_recheck();
                    self.update_frame_timer();
                }
                Some((LRESULT(0), DeferredAction::None))
            }
            WM_SHOWWINDOW => {
                if wparam.0 != 0 {
                    disable_window_border(self.hwnd);
                    self.apply_hit_regions();
                }
                Some((LRESULT(0), DeferredAction::None))
            }
            WM_DPICHANGED | WM_DISPLAYCHANGE => {
                if !self.locked {
                    let old_v = self.virtual_rect;
                    let old_sf = self.scale_factor;
                    let center_screen_x = old_v.x + self.view.center.x * old_sf;
                    let center_screen_y = old_v.y + self.view.center.y * old_sf;

                    self.prepare_virtual_overlay(None);

                    let new_center = Point::new(
                        (center_screen_x - self.virtual_rect.x) / self.scale_factor,
                        (center_screen_y - self.virtual_rect.y) / self.scale_factor,
                    );
                    if let Some(natural) = self.natural {
                        let area = self.active_work_area(Some(new_center));
                        let g = make_geometry_for(natural, self.rotation, area, self.canvas);
                        let areas = self.logical_work_areas();
                        let c = keep_view_visible_with_geometry(
                            new_center,
                            self.view.scale,
                            g,
                            &areas,
                            self.canvas,
                        );
                        self.geometry = Some(g);
                        self.view.center = c;
                        self.refresh_media_surface_resolution();
                        self.update_media_visual_transform();
                    }
                    self.hud_dirty = true;
                    self.sync_ui_and_commit();
                }
                Some((LRESULT(0), DeferredAction::None))
            }
            WM_SYSCOMMAND => {
                // Handle taskbar "Close window" & Alt+F4 outside DefWindowProcW to avoid RefCell re-entrancy.
                if (wparam.0 as u32 & 0xFFF0) == SC_CLOSE {
                    Some((LRESULT(0), DeferredAction::CloseWindow))
                } else {
                    None
                }
            }
            WM_CLOSE => Some((LRESULT(0), DeferredAction::CloseWindow)),
            WM_DESTROY => {
                self.remember_current_monitor();
                self.unload_current_media();
                self.ctx.image_loader.remove_window(self.hwnd);
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_FRAME);
                    let _ = KillTimer(Some(self.hwnd), TIMER_HUD_HIDE);
                    let _ = KillTimer(Some(self.hwnd), TIMER_ANIM_IMAGE);
                    let _ = KillTimer(Some(self.hwnd), TIMER_BORDER_RECHECK);
                }
                Some((LRESULT(0), DeferredAction::WindowDestroyed))
            }
            _ => None,
        }
    }
}

impl Drop for ViewerWindow {
    fn drop(&mut self) {
        self.unload_current_media();
    }
}

#[derive(Clone, Copy)]
enum MoveTarget {
    Next,
    Prev,
    First,
    Last,
}

fn is_key_down(vk: u16) -> bool {
    unsafe { (GetKeyState(vk as i32) as u16 & 0x8000) != 0 }
}
