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
pub const MIN_VISIBLE_EDGE: f32 = 48.0;
pub const HUD_HIDE_DELAY_MS: u32 = 450;
pub const MIN_COMPACT_WINDOW_WIDTH: f32 = 220.0;
pub const MIN_COMPACT_WINDOW_HEIGHT: f32 = 140.0;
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

pub fn union_rects(rects: &[Rect]) -> Option<Rect> {
    if rects.is_empty() {
        return None;
    }

    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;

    for r in rects {
        min_x = min_x.min(r.x);
        min_y = min_y.min(r.y);
        max_x = max_x.max(r.x + r.w);
        max_y = max_y.max(r.y + r.h);
    }

    Some(Rect::new(min_x, min_y, max_x - min_x, max_y - min_y))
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

pub fn logical_work_areas(work_areas: &[Rect], virtual_rect: Rect, scale_factor: f32) -> Vec<Rect> {
    let sf = if scale_factor > 0.0 { scale_factor } else { 1.0 };
    work_areas
        .iter()
        .map(|area| {
            Rect::new(
                (area.x - virtual_rect.x) / sf,
                (area.y - virtual_rect.y) / sf,
                (area.w / sf).max(80.0),
                (area.h / sf).max(80.0),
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

/// Computes fitted media geometry strictly bounded within the active single
/// monitor's work area so images and videos never open wider or taller than
/// the monitor resolution.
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

    let bound_w = area.map_or(fallback_canvas.w, |a| a.w).max(1.0);
    let bound_h = area.map_or(fallback_canvas.h, |a| a.h).max(1.0);
    let fit_w = (bound_w * 0.88).min(bound_w).max(1.0);
    let fit_h = (bound_h * 0.82).min(bound_h).max(1.0);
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

/// Computes compact pinned-window bounds: capped to the active monitor's
/// dimensions while freely positioned across the entire multi-monitor desktop
/// with zero screen-edge gap.
pub fn compute_compact_lock_layout(
    media_rect: Rect,
    virtual_rect: Rect,
    active_monitor_logical: Size,
    current_view: View,
    scale_factor: f32,
) -> CompactLockLayout {
    let sf = if scale_factor > 0.0 { scale_factor } else { 1.0 };
    let total_w = (virtual_rect.w / sf).max(1.0);
    let total_h = (virtual_rect.h / sf).max(1.0);
    let cap_w = active_monitor_logical.w.min(total_w).max(1.0);
    let cap_h = active_monitor_logical.h.min(total_h).max(1.0);

    let desired_w = media_rect.w.max(MIN_COMPACT_WINDOW_WIDTH).min(cap_w);
    let desired_h = media_rect.h.max(MIN_COMPACT_WINDOW_HEIGHT).min(cap_h);

    let desired_x = media_rect.x - (desired_w - media_rect.w) * 0.5;
    let desired_y = media_rect.y - (desired_h - media_rect.h) * 0.5;

    let clamped_x = clamp(desired_x, 0.0, (total_w - desired_w).max(0.0));
    let clamped_y = clamp(desired_y, 0.0, (total_h - desired_h).max(0.0));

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
    fn logical_work_areas_have_no_screen_edge_gap() {
        let m1 = Rect::new(0.0, 0.0, 1920.0, 1040.0);
        let m2 = Rect::new(1920.0, 0.0, 1920.0, 1080.0);
        let virtual_rect = union_rects(&[m1, m2]).unwrap();
        let areas = logical_work_areas(&[m1, m2], virtual_rect, 1.0);
        assert_eq!(areas[0], Rect::new(0.0, 0.0, 1920.0, 1040.0));
        assert_eq!(areas[1], Rect::new(1920.0, 0.0, 1920.0, 1080.0));
    }

    #[test]
    fn geometry_never_opens_wider_or_taller_than_active_monitor() {
        let virtual_canvas = Size::new(3840.0, 1080.0);
        let single_monitor = Some(Rect::new(0.0, 0.0, 1920.0, 1040.0));

        // Huge 8K panorama must fit inside single monitor, NOT dual-monitor width
        let wide = make_geometry_for(Size::new(7680.0, 2160.0), 0, single_monitor, virtual_canvas);
        assert!(wide.box_size.w <= 1920.0);
        assert!(wide.box_size.h <= 1040.0);

        // Tall vertical image rotated 90 degrees
        let tall = make_geometry_for(Size::new(1000.0, 6000.0), 90, single_monitor, virtual_canvas);
        assert!(tall.box_size.w <= 1920.0);
        assert!(tall.box_size.h <= 1040.0);

        // Small image should not upscale
        let small = make_geometry_for(Size::new(200.0, 100.0), 90, single_monitor, virtual_canvas);
        assert!((small.image.w - 200.0).abs() < 0.01);
        assert!((small.box_size.w - 100.0).abs() < 0.01);
        assert!((small.box_size.h - 200.0).abs() < 0.01);
    }

    #[test]
    fn compact_lock_spans_monitors_without_edge_gap_and_caps_size() {
        let virtual_rect = Rect::new(0.0, 0.0, 3840.0, 1080.0);
        let mon_size = Size::new(1920.0, 1040.0);

        // Media flush at left edge (x = 0) stays flush at x = 0
        let edge_media = Rect::new(0.0, 0.0, 400.0, 300.0);
        let view_edge = View {
            scale: 1.0,
            center: Point::new(200.0, 150.0),
        };
        let edge_layout =
            compute_compact_lock_layout(edge_media, virtual_rect, mon_size, view_edge, 1.0);
        assert_eq!(edge_layout.native_rect.x, 0.0);
        assert_eq!(edge_layout.native_rect.y, 0.0);

        // Media straddling seam between monitor 1 and monitor 2 stays straddling
        let seam_media = Rect::new(1720.0, 200.0, 400.0, 300.0);
        let view_seam = View {
            scale: 1.0,
            center: Point::new(1920.0, 350.0),
        };
        let seam_layout =
            compute_compact_lock_layout(seam_media, virtual_rect, mon_size, view_seam, 1.0);
        assert_eq!(seam_layout.native_rect.x, 1720.0);
        assert_eq!(seam_layout.native_rect.w, 400.0);

        // Huge zoomed-in media is still capped to active monitor resolution
        let huge_media = Rect::new(100.0, 100.0, 4000.0, 3000.0);
        let view_huge = View {
            scale: 3.0,
            center: Point::new(2100.0, 1600.0),
        };
        let clamped =
            compute_compact_lock_layout(huge_media, virtual_rect, mon_size, view_huge, 1.0);
        assert!(clamped.native_rect.w <= mon_size.w);
        assert!(clamped.native_rect.h <= mon_size.h);
    }
}
