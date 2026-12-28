//! Resizing RMA's windows by their edges on Linux. The windows draw their
//! own title bar, so the desktop gives them no border to drag, and the
//! webviews fill the window to its last pixel. Tauri's own edge handler skips
//! webviews placed as children of a window, which is what every webview is in
//! a build with the built-in browser. So each webview takes the pointer
//! within a few pixels of the window's edge and hands it to the desktop.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::gdk::{Cursor, CursorType, EventMask, EventType, ModifierType, WindowEdge, WindowState};
use gtk::glib::Propagation;
use gtk::prelude::*;
use tauri::Webview;

/// How far into the window an edge reaches, in logical pixels: the same as
/// Tauri's own.
const INSET: i32 = 5;

/// How far along an edge its corner reaches, so a corner is easy to hit.
const CORNER: i32 = 14;

/// Which edge of a `width` by `height` area this point takes hold of.
fn edge_at(width: i32, height: i32, x: i32, y: i32) -> Option<WindowEdge> {
    if x < 0 || y < 0 || x >= width || y >= height {
        return None;
    }
    let near = |reach: i32| {
        (
            x < reach,
            x >= width - reach,
            y < reach,
            y >= height - reach,
        )
    };
    let (left, right, top, bottom) = near(INSET);
    if !(left || right || top || bottom) {
        return None;
    }
    let (west, east, north, south) = near(CORNER);
    Some(match (west, east, north, south) {
        (true, _, true, _) => WindowEdge::NorthWest,
        (_, true, true, _) => WindowEdge::NorthEast,
        (true, _, _, true) => WindowEdge::SouthWest,
        (_, true, _, true) => WindowEdge::SouthEast,
        _ if left => WindowEdge::West,
        _ if right => WindowEdge::East,
        _ if top => WindowEdge::North,
        _ => WindowEdge::South,
    })
}

fn pointer(edge: WindowEdge) -> CursorType {
    match edge {
        WindowEdge::West => CursorType::LeftSide,
        WindowEdge::East => CursorType::RightSide,
        WindowEdge::North => CursorType::TopSide,
        WindowEdge::South => CursorType::BottomSide,
        WindowEdge::NorthWest => CursorType::TopLeftCorner,
        WindowEdge::NorthEast => CursorType::TopRightCorner,
        WindowEdge::SouthWest => CursorType::BottomLeftCorner,
        _ => CursorType::BottomRightCorner,
    }
}

/// The window's edge under a point of the webview, and the window to resize.
/// None where there is nothing to drag: inside the page, or in a window that
/// is maximized, full screen, of a fixed size or framed by the desktop.
///
/// Measured in the box that holds the webviews, not in the window: on Wayland
/// the window's own size counts the invisible margin around it.
fn grip(webview: &webkit2gtk::WebView, at: (f64, f64)) -> Option<(gtk::gdk::Window, WindowEdge)> {
    let window = webview.toplevel()?.downcast::<gtk::Window>().ok()?;
    if window.is_decorated() || !window.is_resizable() || window.is_maximized() {
        return None;
    }
    let surface = window.window()?;
    if surface.state().contains(WindowState::FULLSCREEN) {
        return None;
    }
    let room = webview.parent()?;
    let (x, y) = webview.translate_coordinates(&room, at.0.floor() as i32, at.1.floor() as i32)?;
    let edge = edge_at(room.allocated_width(), room.allocated_height(), x, y)?;
    Some((surface, edge))
}

/// Let the window be resized from the edges this webview covers.
pub fn resize_from_edges(webview: &Webview) {
    let _ = webview.with_webview(|platform| attach(&platform.inner()));
}

fn attach(webview: &webkit2gtk::WebView) {
    webview.add_events(
        EventMask::POINTER_MOTION_MASK
            | EventMask::BUTTON1_MOTION_MASK
            | EventMask::BUTTON_PRESS_MASK
            | EventMask::LEAVE_NOTIFY_MASK
            | EventMask::TOUCH_MASK,
    );

    // The page's own cursor while an edge shows its arrows. The page isn't
    // told about the edge, so it would not put its cursor back itself.
    let kept: Rc<RefCell<Option<Option<Cursor>>>> = Rc::default();
    let restore = {
        let kept = kept.clone();
        move |webview: &webkit2gtk::WebView| {
            if let (Some(cursor), Some(surface)) = (kept.borrow_mut().take(), webview.window()) {
                surface.set_cursor(cursor.as_ref());
            }
        }
    };

    let leave = restore.clone();
    webview.connect_motion_notify_event(move |webview, event| {
        // A selection or a slider dragged to the edge stays the page's.
        let dragging = event.state().contains(ModifierType::BUTTON1_MASK);
        let Some((_, edge)) = (!dragging)
            .then(|| grip(webview, event.position()))
            .flatten()
        else {
            leave(webview);
            return Propagation::Proceed;
        };
        if let Some(surface) = webview.window() {
            let mut kept = kept.borrow_mut();
            if kept.is_none() {
                *kept = Some(surface.cursor());
            }
            surface.set_cursor(Cursor::for_display(&surface.display(), pointer(edge)).as_ref());
        }
        Propagation::Stop
    });
    webview.connect_leave_notify_event(move |webview, _| {
        restore(webview);
        Propagation::Proceed
    });

    webview.connect_button_press_event(|webview, event| {
        if event.button() != 1 || event.event_type() != EventType::ButtonPress {
            return Propagation::Proceed;
        }
        let Some((surface, edge)) = grip(webview, event.position()) else {
            return Propagation::Proceed;
        };
        let (x, y) = event.root();
        surface.begin_resize_drag(edge, 1, x as i32, y as i32, event.time());
        Propagation::Stop
    });

    // Only a touch's first event may start the drag: a second one asks the
    // desktop with a serial it has already used.
    webview.connect_touch_event(|webview, event| {
        if event.event_type() != EventType::TouchBegin {
            return Propagation::Proceed;
        }
        let (Some(at), Some((x, y)), Some(device)) =
            (event.coords(), event.root_coords(), event.device())
        else {
            return Propagation::Proceed;
        };
        let Some((surface, edge)) = grip(webview, at) else {
            return Propagation::Proceed;
        };
        surface.begin_resize_drag_for_device(edge, &device, 0, x as i32, y as i32, event.time());
        Propagation::Stop
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_edges_and_corners_take_hold_and_the_page_does_not() {
        let at = |x, y| edge_at(1000, 700, x, y);
        assert_eq!(at(0, 350), Some(WindowEdge::West));
        assert_eq!(at(999, 350), Some(WindowEdge::East));
        assert_eq!(at(500, 0), Some(WindowEdge::North));
        assert_eq!(at(500, 699), Some(WindowEdge::South));
        assert_eq!(at(0, 0), Some(WindowEdge::NorthWest));
        assert_eq!(at(999, 0), Some(WindowEdge::NorthEast));
        assert_eq!(at(0, 699), Some(WindowEdge::SouthWest));
        assert_eq!(at(999, 699), Some(WindowEdge::SouthEast));
        assert_eq!(at(500, 350), None);
        // Just inside the inset, and just past it.
        assert_eq!(at(995, 350), Some(WindowEdge::East));
        assert_eq!(at(994, 350), None);
    }

    #[test]
    fn a_corner_is_longer_along_its_edges_than_the_edge_is_deep() {
        assert_eq!(edge_at(1000, 700, 999, 690), Some(WindowEdge::SouthEast));
        assert_eq!(edge_at(1000, 700, 990, 699), Some(WindowEdge::SouthEast));
        // The room inside the corner is still the page's.
        assert_eq!(edge_at(1000, 700, 990, 690), None);
    }

    #[test]
    fn a_point_outside_takes_nothing() {
        assert_eq!(edge_at(1000, 700, -1, 350), None);
        assert_eq!(edge_at(1000, 700, 1000, 350), None);
        assert_eq!(edge_at(1000, 700, 500, 700), None);
    }
}
