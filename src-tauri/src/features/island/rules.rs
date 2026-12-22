//! The island's placement and pointer rules, with no window in sight.

use crate::overlays::Bounds;

/// The window while the island is unfolded, in logical pixels.
pub(crate) const PANEL: (f64, f64) = (720.0, 320.0);
/// The folded island that shows something, and the strip that shows nothing.
pub(crate) const FOLDED: (f64, f64) = (80.0, 24.0);
pub(crate) const STRIP: (f64, f64) = (240.0, 6.0);
/// The compact island; anything taller is open.
pub(crate) const COMPACT_HEIGHT: f64 = 32.0;
/// The tile a corner island rests as, and its room from the work area's edges.
pub(crate) const TILE: (f64, f64) = (60.0, 60.0);
const CORNER_MARGIN: f64 = 10.0;
/// Around the shape, what still counts as on it: a click is never swallowed.
const HIT_MARGIN: f64 = 14.0;
/// How far around the window the pointer is still worth telling the page about.
const NEAR_ZONE: f64 = 420.0;
/// Below the folded window, what still wakes it, in physical pixels.
const WAKE_BELOW: f64 = 2.0;

/// The island shape, in the window's logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shape {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Whether the window takes the mouse with the pointer at `(x, y)`. With the
/// left button down over the panel (a file being dragged) all of it does.
pub(crate) fn hit_test(
    shape: Option<Shape>,
    (x, y): (f64, f64),
    left_down_over_panel: bool,
) -> bool {
    left_down_over_panel
        || shape.is_some_and(|r| {
            r.w > 0.0
                && x >= r.x - HIT_MARGIN
                && x <= r.x + r.w + HIT_MARGIN
                && y >= r.y - HIT_MARGIN
                && y <= r.y + r.h + HIT_MARGIN
        })
}

pub(crate) fn near_zone((x, y): (f64, f64), (w, h): (f64, f64)) -> bool {
    x >= -NEAR_ZONE && x <= w + NEAR_ZONE && y >= -NEAR_ZONE && y <= h + NEAR_ZONE
}

/// Whether a pointer, relative to the folded window in physical pixels, wakes it.
pub(crate) fn wakes((x, y): (f64, f64), (w, h): (f64, f64)) -> bool {
    x >= 0.0 && y >= 0.0 && x <= w && y <= h + WAKE_BELOW
}

/// A folded island stays inside the panel and at least a pixel big.
pub(crate) fn clamp_folded((w, h): (f64, f64)) -> (f64, f64) {
    let ok = |v: f64, max: f64| {
        if v.is_finite() {
            v.clamp(1.0, max)
        } else {
            max
        }
    };
    (ok(w, PANEL.0), ok(h, PANEL.1))
}

/// How far a taskbar docked at the top pushes the island down. Anything outside
/// 0..200 is nonsense from the system and moves nothing.
pub(crate) fn top_inset_from(monitor_y: i32, work_y: i32) -> i32 {
    let inset = work_y.saturating_sub(monitor_y);
    if (0..=200).contains(&inset) {
        inset
    } else {
        0
    }
}

/// Centred at the top of the monitor, below a top taskbar; or, for a corner,
/// held 10 px inside that corner of the work area.
pub(crate) fn island_bounds(
    monitor: Bounds,
    work: Bounds,
    scale: f64,
    (w, h): (f64, f64),
    position: &str,
) -> Bounds {
    let width = (w * scale).round().max(1.0) as u32;
    let height = (h * scale).round().max(1.0) as u32;
    let margin = (CORNER_MARGIN * scale).round() as i32;
    let (x, y) = match position.split_once('-') {
        Some((edge, side)) => (
            if side == "right" {
                work.x + work.width as i32 - margin - width as i32
            } else {
                work.x + margin
            },
            if edge == "bottom" {
                work.y + work.height as i32 - margin - height as i32
            } else {
                work.y + margin
            },
        ),
        None => (
            monitor.x + (monitor.width as i32 - width as i32) / 2,
            monitor.y + top_inset_from(monitor.y, work.y),
        ),
    };
    Bounds {
        x,
        y,
        width,
        height,
    }
}

/// The webview zoom that makes a CSS pixel one of the window's logical pixels,
/// or `None` when it already is (within 2%) or the numbers are no use.
pub(crate) fn zoom_correction(current: f64, scale: f64, dpr: f64) -> Option<f64> {
    if !dpr.is_finite() || !scale.is_finite() || dpr <= 0.0 || scale <= 0.0 {
        return None;
    }
    if (dpr - scale).abs() / scale < 0.02 {
        return None;
    }
    Some((current * (scale / dpr)).clamp(0.25, 4.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_is_left_alone_when_it_matches_within_two_percent() {
        assert_eq!(zoom_correction(1.0, 1.0, 1.0), None);
        assert_eq!(zoom_correction(1.0, 1.25, 1.25), None);
        assert_eq!(zoom_correction(1.0, 1.0, 1.01), None);
    }

    #[test]
    fn zoom_corrects_a_dpi_mismatch() {
        assert_eq!(zoom_correction(1.0, 1.0, 1.25), Some(0.8));
        assert_eq!(zoom_correction(1.0, 1.25, 1.5625), Some(0.8));
        assert_eq!(zoom_correction(1.0, 1.5, 1.0), Some(1.5));
        assert_eq!(zoom_correction(1.0, 4.0, 0.5), Some(4.0));
    }

    #[test]
    fn zoom_ignores_numbers_that_are_no_use() {
        assert_eq!(zoom_correction(1.0, 0.0, 1.0), None);
        assert_eq!(zoom_correction(1.0, 1.0, -1.0), None);
        assert_eq!(zoom_correction(1.0, f64::NAN, 1.0), None);
        assert_eq!(zoom_correction(1.0, 1.0, f64::INFINITY), None);
    }

    #[test]
    fn a_top_taskbar_moves_the_island_down_and_nothing_else_does() {
        assert_eq!(top_inset_from(0, 0), 0);
        assert_eq!(top_inset_from(-1080, -1032), 48);
        assert_eq!(top_inset_from(0, 200), 200);
        assert_eq!(top_inset_from(0, 201), 0);
        assert_eq!(top_inset_from(0, -20), 0);
    }

    #[test]
    fn the_island_is_centred_on_its_monitor_in_physical_pixels() {
        let monitor = Bounds {
            x: -2560,
            y: -200,
            width: 2560,
            height: 1440,
        };
        let work = Bounds {
            y: -128,
            height: 1368,
            ..monitor
        };
        assert_eq!(
            island_bounds(monitor, work, 1.5, PANEL, "top"),
            Bounds {
                x: -1820,
                y: -128,
                width: 1080,
                height: 480
            }
        );
    }

    #[test]
    fn a_corner_island_keeps_10_px_from_the_work_area_edges() {
        let monitor = Bounds {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        };
        // A taskbar along the bottom.
        let work = Bounds {
            height: 1032,
            ..monitor
        };
        let at = |position, size| {
            let b = island_bounds(monitor, work, 1.0, size, position);
            (b.x, b.y)
        };
        assert_eq!(at("top-left", TILE), (10, 10));
        assert_eq!(at("top-right", TILE), (1850, 10));
        assert_eq!(at("bottom-left", PANEL), (10, 702));
        assert_eq!(at("bottom-right", PANEL), (1190, 702));
        // The hit rect of a tile in a bottom right panel, with its margin.
        let shape = Some(Shape {
            x: 660.0,
            y: 260.0,
            w: 60.0,
            h: 60.0,
        });
        assert!(hit_test(shape, (646.0, 246.0), false));
        assert!(!hit_test(shape, (645.0, 280.0), false));
    }

    #[test]
    fn a_folded_island_stays_inside_the_panel() {
        assert_eq!(clamp_folded((160.0, 26.0)), (160.0, 26.0));
        assert_eq!(clamp_folded((5000.0, 900.0)), PANEL);
        assert_eq!(clamp_folded((0.0, -3.0)), (1.0, 1.0));
        assert_eq!(clamp_folded((f64::NAN, 26.0)), (PANEL.0, 26.0));
    }

    #[test]
    fn the_shape_takes_the_mouse_with_a_14_px_margin() {
        let shape = Some(Shape {
            x: 216.0,
            y: 0.0,
            w: 288.0,
            h: 32.0,
        });
        assert!(hit_test(shape, (300.0, 10.0), false));
        assert!(hit_test(shape, (202.0, 46.0), false));
        assert!(!hit_test(shape, (201.0, 10.0), false));
        assert!(!hit_test(shape, (300.0, 47.0), false));
        assert!(!hit_test(None, (360.0, 10.0), false));
        assert!(hit_test(shape, (10.0, 300.0), true));
    }

    #[test]
    fn only_a_pointer_near_the_island_is_followed() {
        assert!(near_zone((360.0, 10.0), PANEL));
        assert!(near_zone((-400.0, PANEL.1 + 400.0), PANEL));
        assert!(!near_zone((-500.0, 10.0), PANEL));
        assert!(!near_zone((360.0, PANEL.1 + 900.0), PANEL));
    }

    #[test]
    fn the_folded_window_wakes_up_to_two_pixels_below_it() {
        assert!(wakes((120.0, 8.0), STRIP));
        assert!(!wakes((120.0, 9.0), STRIP));
        assert!(!wakes((-1.0, 2.0), STRIP));
    }
}
