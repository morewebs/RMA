#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy)]
pub(crate) enum Align {
    Start,
    Center,
    End,
}

/// Scale dimensions and insets, never the desktop origin. The window may
/// shrink into a small work area, and an inset yields before the window does.
pub(crate) fn place(
    work: Bounds,
    scale: f64,
    size: (f64, f64),
    anchor: (Align, Align),
    inset: f64,
) -> Option<Bounds> {
    if [scale, size.0, size.1]
        .iter()
        .any(|n| !n.is_finite() || *n <= 0.0)
        || !inset.is_finite()
        || inset < 0.0
        || work.width == 0
        || work.height == 0
    {
        return None;
    }
    let axis = |origin: i32, available: u32, want: f64, align: Align| {
        let size = (want * scale).round().clamp(1.0, f64::from(available)) as u32;
        let free = available - size;
        let inset = (inset * scale).round().min(f64::from(free)) as u32;
        let offset = match align {
            Align::Start => inset,
            Align::Center => free / 2,
            Align::End => free - inset,
        };
        Some((
            i32::try_from(i64::from(origin) + i64::from(offset)).ok()?,
            size,
        ))
    };
    let (x, width) = axis(work.x, work.width, size.0, anchor.0)?;
    let (y, height) = axis(work.y, work.height, size.1, anchor.1)?;
    Some(Bounds {
        x,
        y,
        width,
        height,
    })
}

/// Logical pixels relative to the undecorated overlay's origin.
#[derive(Clone, Copy)]
pub(crate) struct HitRegion {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Copy)]
pub(crate) enum ClickMode {
    Through,
    Interactive,
    Region(HitRegion),
}

pub(crate) fn ignore_cursor(
    visible: bool,
    mode: ClickMode,
    cursor: impl FnOnce() -> Option<(f64, f64)>,
) -> bool {
    if !visible {
        return true;
    }
    match mode {
        ClickMode::Through => true,
        ClickMode::Interactive => false,
        ClickMode::Region(r) => !cursor()
            .is_some_and(|(x, y)| x >= r.x && y >= r.y && x < r.x + r.width && y < r.y + r.height),
    }
}

pub(crate) const SCHEME: &str = "rma-overlay";
pub(crate) const PAGE: &str = "rma-overlay://localhost/index.html";

pub(crate) fn overlay_label(kind: &str) -> Option<String> {
    (kind.len() <= 48
        && kind.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && kind.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        }))
    .then(|| format!("ovl-{kind}"))
}

pub(crate) fn page_url(url: &str) -> bool {
    // WebView2 maps custom protocols to synthetic HTTP origins before the
    // navigation callback. Neither form goes to the Vite dev server.
    matches!(url, PAGE | "http://rma-overlay.localhost/index.html")
}

#[cfg(test)]
#[path = "rules_tests.rs"]
mod tests;
