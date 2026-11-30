#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    pub w: f32,
    pub h: f32,
}

impl Size {
    pub const fn new(w: f32, h: f32) -> Self {
        Self { w, h }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    pub fn center(self) -> Point {
        Point::new(self.x + self.w * 0.5, self.y + self.h * 0.5)
    }

    pub fn contains(self, p: Point) -> bool {
        p.x >= self.x && p.x <= self.right() && p.y >= self.y && p.y <= self.bottom()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    pub image: Size,
    pub box_size: Size,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub scale: f32,
    pub center: Point,
}

#[derive(Clone, Debug)]
pub struct OverlaySnapshot {
    pub virtual_rect: Rect,
    pub work_areas: Vec<Rect>,
    pub canvas: Size,
    pub view: View,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompactLockLayout {
    pub native_rect: Rect,
    pub compact_canvas: Size,
    pub compact_view: View,
}

pub const MIN_SCALE: f32 = 0.05;
pub const MAX_SCALE: f32 = 48.0;
pub const START_WINDOW_SIZE: f32 = 360.0;
pub const WHEEL_ZOOM_SPEED: f32 = 0.0012;
pub const ZOOM_SMOOTHING: f32 = 0.32;
pub const ZOOM_EPS: f32 = 0.0015;
pub const MONITOR_MARGIN: f32 = 8.0;
// Keep the native overlay a few physical pixels inside the monitor work area.
// Animated wallpaper apps (e.g. Wallpaper Engine) pause whenever another window
// covers a monitor edge-to-edge, even when that window is transparent.
pub const FULLSCREEN_DETECTION_GUARD_PX: f32 = 8.0;
pub const MIN_VISIBLE_EDGE: f32 = 48.0;
pub const HUD_HIDE_DELAY_MS: u32 = 450;
pub const MIN_COMPACT_WINDOW_WIDTH: f32 = 220.0;
pub const MIN_COMPACT_WINDOW_HEIGHT: f32 = 120.0;
pub const MENU_EDGE_PADDING: f32 = 8.0;

#[inline]
pub fn clamp(value: f32, min: f32, max: f32) -> f32 {
    if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }
}

#[inline]
pub fn clamp_f64(value: f64, min: f64, max: f64) -> f64 {
    if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }
}

pub fn distance_to_rect_sq(point: Point, rect: Rect) -> f32 {
    let x = clamp(point.x, rect.x, rect.x + rect.w);
    let y = clamp(point.y, rect.y, rect.y + rect.h);
    let dx = point.x - x;
    let dy = point.y - y;
    dx * dx + dy * dy
}

pub fn intersect_rects(a: Rect, b: Rect) -> Option<Rect> {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    let right = (a.x + a.w).min(b.x + b.w);
    let bottom = (a.y + a.h).min(b.y + b.h);

    if right <= x || bottom <= y {
        return None;
    }
    Some(Rect::new(x, y, right - x, bottom - y))
}

pub fn apply_fullscreen_guard(monitor_work_area: Rect) -> Rect {
    let guard = FULLSCREEN_DETECTION_GUARD_PX
        .min(((monitor_work_area.w.min(monitor_work_area.h) - 1.0) * 0.5).floor().max(0.0));
    Rect::new(
        monitor_work_area.x + guard,
        monitor_work_area.y + guard,
        (monitor_work_area.w - guard * 2.0).max(1.0),
        (monitor_work_area.h - guard * 2.0).max(1.0),
    )
}

pub fn logical_work_areas(work_areas: &[Rect], virtual_rect: Rect, scale_factor: f32) -> Vec<Rect> {
    let sf = if scale_factor > 0.0 { scale_factor } else { 1.0 };
    work_areas
        .iter()
        .map(|area| {
            Rect::new(
                (area.x - virtual_rect.x) / sf + MONITOR_MARGIN,
                (area.y - virtual_rect.y) / sf + MONITOR_MARGIN,
                (area.w / sf - MONITOR_MARGIN * 2.0).max(80.0),
                (area.h / sf - MONITOR_MARGIN * 2.0).max(80.0),
            )
        })
        .collect()
}

pub fn active_work_area(areas: &[Rect], logical_point: Point) -> Option<Rect> {
    let mut iter = areas.iter().copied();
    let mut best = iter.next()?;
    let mut best_dist = distance_to_rect_sq(logical_point, best);

    for area in iter {
        let d = distance_to_rect_sq(logical_point, area);
        if d < best_dist {
            best = area;
            best_dist = d;
        }
    }

    Some(best)
}

/// Computes fitted media geometry strictly bounded within the active monitor's
/// work area so images and videos never open wider or taller than the monitor.
pub fn make_geometry_for(
    natural: Size,
    rotation: u16,
    area: Option<Rect>,
    fallback_canvas: Size,
) -> Geometry {
    let w = natural.w.max(1.0);
    let h = natural.h.max(1.0);
    let swapped = rotation % 180 != 0;
    let rotated = if swapped {
        Size::new(h, w)
    } else {
        Size::new(w, h)
    };

    let max_w = (fallback_canvas.w - MONITOR_MARGIN * 2.0).max(1.0);
    let max_h = (fallback_canvas.h - MONITOR_MARGIN * 2.0).max(1.0);
    let fit_w = area.map_or(max_w * 0.88, |a| a.w * 0.88).min(max_w).max(1.0);
    let fit_h = area.map_or(max_h * 0.88, |a| a.h * 0.88).min(max_h).max(1.0);
    let base = (fit_w / rotated.w).min(fit_h / rotated.h).min(1.0);

    let image = Size::new((w * base).max(1.0), (h * base).max(1.0));
    let box_size = if swapped {
        Size::new(image.h, image.w)
    } else {
        image
    };

    Geometry { image, box_size }
}

pub fn keep_view_visible_with_geometry(
    center: Point,
    scale: f32,
    g: Geometry,
    areas: &[Rect],
    canvas: Size,
) -> Point {
    let half_w = (g.box_size.w * scale) * 0.5;
    let half_h = (g.box_size.h * scale) * 0.5;
    let image_rect = Rect::new(center.x - half_w, center.y - half_h, half_w * 2.0, half_h * 2.0);

    let fallback = Rect::new(0.0, 0.0, canvas.w, canvas.h);
    let candidates: &[Rect] = if areas.is_empty() {
        std::slice::from_ref(&fallback)
    } else {
        areas
    };

    let mut target_area = candidates[0];
    let mut best_score = f32::NEG_INFINITY;

    for &area in candidates {
        let score = if let Some(inter) = intersect_rects(image_rect, area) {
            inter.w * inter.h
        } else {
            -distance_to_rect_sq(center, area)
        };
        if score > best_score {
            best_score = score;
            target_area = area;
        }
    }

    let visible_x = MIN_VISIBLE_EDGE.min((target_area.w * 0.5).max(1.0));
    let visible_y = MIN_VISIBLE_EDGE.min((target_area.h * 0.5).max(1.0));

    let min_x = target_area.x + visible_x - half_w;
    let max_x = target_area.x + target_area.w - visible_x + half_w;
    let min_y = target_area.y + visible_y - half_h;
    let max_y = target_area.y + target_area.h - visible_y + half_h;

    Point::new(
        clamp(center.x, min_x.min(max_x), min_x.max(max_x)),
        clamp(center.y, min_y.min(max_y), min_y.max(max_y)),
    )
}

pub fn media_rect_for(g: Geometry, view: View) -> Rect {
    let w = (g.box_size.w * view.scale).max(1.0);
    let h = (g.box_size.h * view.scale).max(1.0);
    Rect::new(view.center.x - w * 0.5, view.center.y - h * 0.5, w, h)
}

/// Computes compact pinned-window bounds, strictly clamped within the active monitor
/// bounds so even a zoomed-in pinned window never exceeds the monitor resolution.
pub fn compute_compact_lock_layout(
    media_rect: Rect,
    virtual_rect: Rect,
    current_view: View,
    scale_factor: f32,
) -> CompactLockLayout {
    let sf = if scale_factor > 0.0 { scale_factor } else { 1.0 };
    let max_w = (virtual_rect.w / sf).max(1.0);
    let max_h = (virtual_rect.h / sf).max(1.0);

    let desired_w = media_rect.w.max(MIN_COMPACT_WINDOW_WIDTH).min(max_w);
    let desired_h = media_rect.h.max(MIN_COMPACT_WINDOW_HEIGHT).min(max_h);

    let desired_x = media_rect.x - (desired_w - media_rect.w) * 0.5;
    let desired_y = media_rect.y - (desired_h - media_rect.h) * 0.5;

    let clamped_x = clamp(desired_x, 0.0, (max_w - desired_w).max(0.0));
    let clamped_y = clamp(desired_y, 0.0, (max_h - desired_h).max(0.0));

    let native_rect = Rect::new(
        virtual_rect.x + clamped_x * sf,
        virtual_rect.y + clamped_y * sf,
        (desired_w * sf).min(virtual_rect.w),
        (desired_h * sf).min(virtual_rect.h),
    );
    let compact_canvas = Size::new(desired_w, desired_h);
    let compact_view = View {
        scale: current_view.scale,
        center: Point::new(
            current_view.center.x - clamped_x,
            current_view.center.y - clamped_y,
        ),
    };
    CompactLockLayout {
        native_rect,
        compact_canvas,
        compact_view,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_keeps_overlay_inside_monitor_resolution() {
        let full = Rect::new(0.0, 0.0, 1920.0, 1040.0);
        let guarded = apply_fullscreen_guard(full);
        assert_eq!(guarded, Rect::new(8.0, 8.0, 1904.0, 1024.0));
        assert!(guarded.w <= full.w && guarded.h <= full.h);
    }

    #[test]
    fn geometry_never_opens_wider_or_taller_than_monitor() {
        let canvas = Size::new(1904.0, 1024.0);
        let area = Some(Rect::new(8.0, 8.0, 1888.0, 1008.0));

        // Huge 8K panorama
        let wide = make_geometry_for(Size::new(7680.0, 2160.0), 0, area, canvas);
        assert!(wide.box_size.w <= canvas.w);
        assert!(wide.box_size.h <= canvas.h);

        // Tall vertical image rotated 90 degrees
        let tall = make_geometry_for(Size::new(1000.0, 6000.0), 90, area, canvas);
        assert!(tall.box_size.w <= canvas.w);
        assert!(tall.box_size.h <= canvas.h);

        // Small image should not upscale
        let small = make_geometry_for(Size::new(200.0, 100.0), 90, area, canvas);
        assert!((small.image.w - 200.0).abs() < 0.01);
        assert!((small.box_size.w - 100.0).abs() < 0.01);
        assert!((small.box_size.h - 200.0).abs() < 0.01);
    }

    #[test]
    fn compact_lock_enforces_minimum_and_clamps_to_monitor() {
        let virtual_rect = Rect::new(8.0, 8.0, 1904.0, 1024.0);

        // Small image gets minimum compact window for menu
        let small_media = Rect::new(500.0, 300.0, 64.0, 64.0);
        let view_small = View {
            scale: 1.0,
            center: Point::new(532.0, 332.0),
        };
        let layout = compute_compact_lock_layout(small_media, virtual_rect, view_small, 1.0);
        assert_eq!(layout.compact_canvas.w, MIN_COMPACT_WINDOW_WIDTH);
        assert_eq!(layout.compact_canvas.h, MIN_COMPACT_WINDOW_HEIGHT);

        // Huge zoomed-in media is strictly clamped to monitor bounds
        let huge_media = Rect::new(-500.0, -400.0, 4000.0, 3000.0);
        let view_huge = View {
            scale: 3.0,
            center: Point::new(1500.0, 1100.0),
        };
        let clamped = compute_compact_lock_layout(huge_media, virtual_rect, view_huge, 1.0);
        assert!(clamped.native_rect.w <= virtual_rect.w);
        assert!(clamped.native_rect.h <= virtual_rect.h);
    }
}
