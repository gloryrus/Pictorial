use crate::geometry::{clamp, Geometry, Point, Rect, Size, View, MENU_EDGE_PADDING};
use crate::i18n::Strings;
use crate::media::{format_time, VIDEO_SPEEDS};

pub const OPEN_BUTTON_WIDTH: f32 = 290.0;
pub const OPEN_BUTTON_HEIGHT: f32 = 50.0;
pub const OPEN_BUTTON_RADIUS: f32 = 10.0;

pub const HUD_RADIUS: f32 = 18.0;
pub const HUD_PAD_X: f32 = 14.0;
pub const HUD_PAD_Y: f32 = 8.0;
pub const HUD_ROW_GAP: f32 = 8.0;
pub const HUD_MAIN_HEIGHT: f32 = 28.0;
pub const HUD_VIDEO_HEIGHT: f32 = 30.0;

pub const CTX_MENU_WIDTH: f32 = 204.0;
pub const CTX_MENU_BTN_HEIGHT: f32 = 34.0;
pub const CTX_MENU_GAP: f32 = 4.0;
pub const CTX_MENU_RADIUS: f32 = 8.0;

pub const SPEED_POPUP_WIDTH: f32 = 68.0;
pub const SPEED_ITEM_HEIGHT: f32 = 28.0;
pub const SPEED_POPUP_GAP: f32 = 4.0;
pub const SPEED_POPUP_RADIUS: f32 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoverTarget {
    None,
    OpenButton,
    HudPrev,
    HudNext,
    HudPlayPause,
    HudSeek,
    HudSpeed,
    HudVolume,
    SpeedOption(usize),
    CtxPlayPause,
    CtxLock,
    CtxClose,
}

#[derive(Clone, Debug)]
pub struct HudLayout {
    /// Outer HUD pill rect in logical window coordinates.
    pub bounds: Rect,
    /// All child rects are in logical window coordinates.
    pub prev_btn: Rect,
    pub title_rect: Rect,
    pub next_btn: Rect,
    pub title_text: String,
    pub video: Option<VideoControlsLayout>,
}

#[derive(Clone, Debug)]
pub struct VideoControlsLayout {
    pub play_btn: Rect,
    pub cur_time_rect: Rect,
    pub cur_time_text: String,
    pub seek_track: Rect,
    pub seek_hit: Rect,
    pub seek_ratio: f32,
    pub dur_time_rect: Rect,
    pub dur_time_text: String,
    pub speed_btn: Rect,
    pub speed_text: String,
    pub volume_label: &'static str,
    pub volume_label_rect: Rect,
    pub volume_track: Rect,
    pub volume_hit: Rect,
    pub volume_ratio: f32,
}

#[derive(Clone, Debug)]
pub struct ContextMenuLayout {
    pub bounds: Rect,
    pub play_pause_btn: Option<Rect>,
    pub play_pause_label: Option<&'static str>,
    pub lock_btn: Rect,
    pub close_btn: Rect,
    pub lock_label: &'static str,
    pub close_label: &'static str,
}

#[derive(Clone, Debug)]
pub struct SpeedMenuLayout {
    pub bounds: Rect,
    pub items: Vec<(Rect, f64, String)>,
}

pub fn open_button_rect(active_area: Option<Rect>, canvas: Size) -> Rect {
    let center = active_area
        .map(Rect::center)
        .unwrap_or_else(|| Point::new(canvas.w * 0.5, canvas.h * 0.5));
    let w = OPEN_BUTTON_WIDTH.min((canvas.w - 16.0).max(80.0));
    let h = OPEN_BUTTON_HEIGHT;
    Rect::new(center.x - w * 0.5, center.y - h * 0.5, w, h)
}

pub fn speed_label(rate: f64) -> String {
    if (rate.fract()).abs() < 1e-6 {
        format!("{}x", rate as i32)
    } else {
        format!("{rate:.1}x")
    }
}

#[allow(clippy::too_many_arguments)]
pub fn compute_hud_layout(
    geometry: Geometry,
    view: View,
    clamp_area: Rect,
    index: usize,
    total: usize,
    file_name: &str,
    is_video: bool,
    video_time: f64,
    video_duration: f64,
    playback_rate: f64,
    volume: f64,
    strings: &'static Strings,
) -> HudLayout {
    let title_text = format!("{}/{} · {}", index + 1, total, file_name);
    let max_hud_w = 760.0f32.min((clamp_area.w - 36.0).max(200.0));

    let hud_w = if is_video {
        720.0f32
            .min((clamp_area.w - 36.0).max(260.0))
            .min(max_hud_w)
    } else {
        let est_text_w = title_text.chars().count() as f32 * 7.6 + 14.0;
        let needed = HUD_PAD_X * 2.0 + 26.0 + 14.0 + est_text_w + 14.0 + 26.0;
        needed.clamp(180.0, max_hud_w)
    };

    let hud_h = if is_video {
        HUD_PAD_Y * 2.0 + HUD_MAIN_HEIGHT + HUD_ROW_GAP + HUD_VIDEO_HEIGHT
    } else {
        HUD_PAD_Y * 2.0 + HUD_MAIN_HEIGHT
    };

    let half_w = hud_w * 0.5;
    // Follow the media directly without catching on monitor edges or seams.
    let center_x = view.center.x;
    let top_y = view.center.y + (geometry.box_size.h * view.scale) * 0.5 + 12.0;

    let bounds = Rect::new(center_x - half_w, top_y, hud_w, hud_h);
    let inner_x = bounds.x + HUD_PAD_X;
    let inner_w = (bounds.w - HUD_PAD_X * 2.0).max(40.0);
    let main_y = bounds.y + HUD_PAD_Y;

    let nav_btn_w = 26.0;
    let prev_btn = Rect::new(inner_x, main_y, nav_btn_w, HUD_MAIN_HEIGHT);
    let next_btn = Rect::new(inner_x + inner_w - nav_btn_w, main_y, nav_btn_w, HUD_MAIN_HEIGHT);
    let title_x = prev_btn.right() + 10.0;
    let title_w = (next_btn.x - 10.0 - title_x).max(20.0);
    let title_rect = Rect::new(title_x, main_y, title_w, HUD_MAIN_HEIGHT);

    let video = if is_video {
        let vy = main_y + HUD_MAIN_HEIGHT + HUD_ROW_GAP;
        let vh = HUD_VIDEO_HEIGHT;
        let gap = 8.0;

        let play_w = 28.0;
        let time_w = 46.0;
        let speed_w = 54.0;
        let vol_lbl_w = if strings.volume.chars().count() > 7 {
            66.0
        } else {
            48.0
        };
        let vol_slider_w = if inner_w > 540.0 { 104.0 } else { 72.0 };

        let fixed_w = play_w + time_w + time_w + speed_w + vol_lbl_w + vol_slider_w + gap * 6.0;
        let seek_w = (inner_w - fixed_w).max(64.0);

        let mut x = inner_x;
        let play_btn = Rect::new(x, vy, play_w, vh);
        x += play_w + gap;

        let cur_time_rect = Rect::new(x, vy, time_w, vh);
        x += time_w + gap;

        let seek_hit = Rect::new(x, vy, seek_w, vh);
        let seek_track = Rect::new(x + 6.0, vy + vh * 0.5 - 2.0, (seek_w - 12.0).max(8.0), 4.0);
        x += seek_w + gap;

        let dur_time_rect = Rect::new(x, vy, time_w, vh);
        x += time_w + gap;

        let speed_btn = Rect::new(x, vy + 2.0, speed_w, vh - 4.0);
        x += speed_w + gap;

        let volume_label_rect = Rect::new(x, vy, vol_lbl_w, vh);
        x += vol_lbl_w + gap;

        let volume_hit = Rect::new(x, vy, (inner_x + inner_w - x).max(40.0), vh);
        let volume_track = Rect::new(
            volume_hit.x + 6.0,
            vy + vh * 0.5 - 2.0,
            (volume_hit.w - 12.0).max(8.0),
            4.0,
        );

        let seek_ratio = if video_duration > 0.0 {
            clamp((video_time / video_duration) as f32, 0.0, 1.0)
        } else {
            0.0
        };
        let volume_ratio = clamp(volume as f32, 0.0, 1.0);

        Some(VideoControlsLayout {
            play_btn,
            cur_time_rect,
            cur_time_text: format_time(video_time),
            seek_track,
            seek_hit,
            seek_ratio,
            dur_time_rect,
            dur_time_text: format_time(video_duration),
            speed_btn,
            speed_text: speed_label(playback_rate),
            volume_label: strings.volume,
            volume_label_rect,
            volume_track,
            volume_hit,
            volume_ratio,
        })
    } else {
        None
    };

    HudLayout {
        bounds,
        prev_btn,
        title_rect,
        next_btn,
        title_text,
        video,
    }
}

pub fn compute_context_menu_layout(
    anchor: Point,
    clamp_area: Rect,
    locked: bool,
    is_video: bool,
    video_paused: bool,
    strings: &'static Strings,
) -> ContextMenuLayout {
    let w = CTX_MENU_WIDTH.min((clamp_area.w - MENU_EDGE_PADDING * 2.0).max(120.0));
    let btn_count = if is_video { 3 } else { 2 };
    let h = CTX_MENU_BTN_HEIGHT * btn_count as f32 + CTX_MENU_GAP * (btn_count - 1) as f32;

    let (x, y) = if locked {
        // Inside compact pinned window, keep menu inside window bounds so buttons stay clickable.
        let min_x = clamp_area.x + MENU_EDGE_PADDING;
        let max_x = (clamp_area.right() - w - MENU_EDGE_PADDING).max(min_x);
        let min_y = clamp_area.y + MENU_EDGE_PADDING;
        let max_y = (clamp_area.bottom() - h - MENU_EDGE_PADDING).max(min_y);
        (clamp(anchor.x, min_x, max_x), clamp(anchor.y, min_y, max_y))
    } else {
        // In free mode, open directly at cursor across monitors and near screen edges.
        (anchor.x, anchor.y)
    };

    let bounds = Rect::new(x, y, w, h);
    let mut cur_y = y;

    let (play_pause_btn, play_pause_label) = if is_video {
        let r = Rect::new(x, cur_y, w, CTX_MENU_BTN_HEIGHT);
        cur_y += CTX_MENU_BTN_HEIGHT + CTX_MENU_GAP;
        let lbl = if video_paused {
            strings.play
        } else {
            strings.pause
        };
        (Some(r), Some(lbl))
    } else {
        (None, None)
    };

    let lock_btn = Rect::new(x, cur_y, w, CTX_MENU_BTN_HEIGHT);
    cur_y += CTX_MENU_BTN_HEIGHT + CTX_MENU_GAP;
    let close_btn = Rect::new(x, cur_y, w, CTX_MENU_BTN_HEIGHT);

    let lock_label = if locked {
        strings.unpin_window
    } else {
        strings.pin_window
    };

    ContextMenuLayout {
        bounds,
        play_pause_btn,
        play_pause_label,
        lock_btn,
        close_btn,
        lock_label,
        close_label: strings.close,
    }
}

pub fn compute_speed_menu_layout(speed_btn: Rect, _clamp_area: Rect) -> SpeedMenuLayout {
    let count = VIDEO_SPEEDS.len();
    let pad = 4.0;
    let w = SPEED_POPUP_WIDTH.max(speed_btn.w);
    let h = pad * 2.0 + count as f32 * SPEED_ITEM_HEIGHT;

    let x = speed_btn.x + (speed_btn.w - w) * 0.5;
    let y = speed_btn.y - SPEED_POPUP_GAP - h;

    let bounds = Rect::new(x, y, w, h);
    let mut items = Vec::with_capacity(count);
    for (i, &speed) in VIDEO_SPEEDS.iter().enumerate() {
        let item_rect = Rect::new(
            x + pad,
            y + pad + i as f32 * SPEED_ITEM_HEIGHT,
            w - pad * 2.0,
            SPEED_ITEM_HEIGHT,
        );
        items.push((item_rect, speed, speed_label(speed)));
    }

    SpeedMenuLayout { bounds, items }
}

pub fn hit_test_hud(hud: &HudLayout, p: Point) -> HoverTarget {
    if !hud.bounds.contains(p) {
        return HoverTarget::None;
    }
    if hud.prev_btn.contains(p) {
        return HoverTarget::HudPrev;
    }
    if hud.next_btn.contains(p) {
        return HoverTarget::HudNext;
    }
    if let Some(ref v) = hud.video {
        if v.play_btn.contains(p) {
            return HoverTarget::HudPlayPause;
        }
        if v.seek_hit.contains(p) {
            return HoverTarget::HudSeek;
        }
        if v.speed_btn.contains(p) {
            return HoverTarget::HudSpeed;
        }
        if v.volume_hit.contains(p) {
            return HoverTarget::HudVolume;
        }
    }
    HoverTarget::None
}

impl HudLayout {
    pub fn translate(&mut self, dx: f32, dy: f32) {
        let shift = |r: &mut Rect| {
            r.x += dx;
            r.y += dy;
        };
        shift(&mut self.bounds);
        shift(&mut self.prev_btn);
        shift(&mut self.title_rect);
        shift(&mut self.next_btn);
        if let Some(ref mut v) = self.video {
            shift(&mut v.play_btn);
            shift(&mut v.cur_time_rect);
            shift(&mut v.seek_track);
            shift(&mut v.seek_hit);
            shift(&mut v.dur_time_rect);
            shift(&mut v.speed_btn);
            shift(&mut v.volume_label_rect);
            shift(&mut v.volume_track);
            shift(&mut v.volume_hit);
        }
    }
}

pub fn slider_ratio(track: Rect, x: f32) -> f32 {
    if track.w <= 0.0 {
        return 0.0;
    }
    clamp((x - track.x) / track.w, 0.0, 1.0)
}
