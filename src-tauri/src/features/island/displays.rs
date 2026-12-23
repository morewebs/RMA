//! Which display the island lives on: a chosen one, the primary one, or the
//! one under the pointer.

use std::collections::BTreeMap;

use tauri::{AppHandle, Monitor};

use super::prefs::{CURSOR, PRIMARY};

/// A display in logical pixels, as a saved choice remembers it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DisplayId {
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl DisplayId {
    pub(crate) fn key(&self) -> String {
        format!(
            "at:{},{}|{}|{}x{}",
            self.x,
            self.y,
            self.name.replace('|', " "),
            self.w,
            self.h
        )
    }

    fn of(monitor: &Monitor) -> Self {
        let scale = monitor.scale_factor();
        let logical = |value: f64| (value / scale).round() as i32;
        let (at, size) = (monitor.position(), monitor.size());
        Self {
            name: monitor.name().cloned().unwrap_or_else(|| "Display".into()),
            x: logical(f64::from(at.x)),
            y: logical(f64::from(at.y)),
            w: logical(f64::from(size.width)),
            h: logical(f64::from(size.height)),
        }
    }
}

/// Which display a saved choice points at, best match first: same place and
/// name; same name and size elsewhere (rearranged); the same name alone when
/// there is one (resolution changed); the same place. `None` means unplugged.
pub(crate) fn pick_display(pref: &str, displays: &[DisplayId]) -> Option<usize> {
    let mut parts = pref.strip_prefix("at:")?.split('|');
    let (x, y) = parts.next()?.split_once(',')?;
    let (x, y) = (x.trim().parse::<i32>().ok()?, y.trim().parse::<i32>().ok()?);
    let name = parts.next();
    let size = parts.next().and_then(|size| {
        let (w, h) = size.split_once('x')?;
        Some((w.parse::<i32>().ok()?, h.parse::<i32>().ok()?))
    });
    let at = |d: &DisplayId| d.x == x && d.y == y;
    if let Some(name) = name {
        if let Some(i) = displays.iter().position(|d| at(d) && d.name == name) {
            return Some(i);
        }
        if let Some((w, h)) = size {
            let same = |d: &DisplayId| d.name == name && d.w == w && d.h == h;
            if let Some(i) = displays.iter().position(same) {
                return Some(i);
            }
        }
        let mut named = displays.iter().enumerate().filter(|(_, d)| d.name == name);
        if let (Some((i, _)), None) = (named.next(), named.next()) {
            return Some(i);
        }
    }
    displays.iter().position(at)
}

/// Whether an island that follows the pointer may move now: never while it is
/// open, so it does not jump away from a reader, or during a drag.
pub(crate) fn should_follow(folded: bool, shape_height: f64, resting: f64, dragging: bool) -> bool {
    !dragging && (folded || shape_height <= resting)
}

/// The monitor for a choice; anything unplugged falls back to the primary one.
pub(crate) fn target(app: &AppHandle, pref: &str, cursor: Option<(f64, f64)>) -> Option<Monitor> {
    let monitors = app.available_monitors().ok()?;
    if pref == CURSOR {
        let under = cursor.and_then(|(x, y)| {
            monitors.iter().position(|m| {
                let (at, size) = (m.position(), m.size());
                x >= f64::from(at.x)
                    && x < f64::from(at.x) + f64::from(size.width)
                    && y >= f64::from(at.y)
                    && y < f64::from(at.y) + f64::from(size.height)
            })
        });
        if let Some(i) = under {
            return monitors.into_iter().nth(i);
        }
    }
    if pref != PRIMARY {
        let ids: Vec<DisplayId> = monitors.iter().map(DisplayId::of).collect();
        if let Some(i) = pick_display(pref, &ids) {
            return monitors.into_iter().nth(i);
        }
    }
    app.primary_monitor()
        .ok()
        .flatten()
        .or_else(|| monitors.into_iter().next())
}

#[derive(serde::Serialize)]
pub struct DisplayChoice {
    pub key: String,
    pub label: String,
    pub primary: bool,
    /// The one a saved choice points at, matched as the island matches it.
    pub chosen: bool,
}

/// The monitor's own name, or its number where it has none to give.
fn label(number: usize, d: &DisplayId, names: &BTreeMap<String, String>) -> String {
    let name = names
        .get(&d.name)
        .cloned()
        .unwrap_or_else(|| format!("Display {number}"));
    format!("{name} - {} x {} at {}, {}", d.w, d.h, d.x, d.y)
}

/// What Windows calls each monitor (`DELL U2720Q`), by the name of the screen
/// it shows (`\\.\DISPLAY1`), which is what a saved choice remembers.
#[cfg(windows)]
fn monitor_names() -> BTreeMap<String, String> {
    use windows::Win32::Devices::Display::{
        DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QueryDisplayConfig,
        DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
        DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
        DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME, QDC_ONLY_ACTIVE_PATHS,
    };
    let text = |wide: &[u16]| {
        let end = wide.iter().position(|c| *c == 0).unwrap_or(wide.len());
        String::from_utf16_lossy(&wide[..end]).trim().to_owned()
    };
    let (mut paths, mut modes) = (0, 0);
    // SAFETY: both counts are live for the call.
    if unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes) }
        .is_err()
    {
        return BTreeMap::new();
    }
    let mut path = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
    let mut mode = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
    // SAFETY: each buffer holds as many entries as the count beside it says.
    let read = unsafe {
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut paths,
            path.as_mut_ptr(),
            &mut modes,
            mode.as_mut_ptr(),
            None,
        )
    };
    if read.is_err() {
        return BTreeMap::new();
    }
    path.iter()
        .take(paths as usize)
        .filter_map(|path| {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                    size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                    adapterId: path.sourceInfo.adapterId,
                    id: path.sourceInfo.id,
                },
                ..Default::default()
            };
            let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                    size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
                    adapterId: path.targetInfo.adapterId,
                    id: path.targetInfo.id,
                },
                ..Default::default()
            };
            // SAFETY: each header is the start of a struct of the size it states.
            let named = unsafe {
                DisplayConfigGetDeviceInfo(&mut source.header) == 0
                    && DisplayConfigGetDeviceInfo(&mut target.header) == 0
            };
            let name = text(&target.monitorFriendlyDeviceName);
            (named && !name.is_empty()).then(|| (text(&source.viewGdiDeviceName), name))
        })
        .collect()
}

/// Elsewhere the system already names a monitor by its model or its port.
#[cfg(not(windows))]
fn monitor_names() -> BTreeMap<String, String> {
    BTreeMap::new()
}

fn choices(
    ids: &[DisplayId],
    primary: Option<&DisplayId>,
    pref: &str,
    names: &BTreeMap<String, String>,
) -> Vec<DisplayChoice> {
    let chosen = pick_display(pref, ids);
    ids.iter()
        .enumerate()
        .map(|(i, d)| DisplayChoice {
            key: d.key(),
            label: label(i + 1, d, names),
            primary: primary == Some(d),
            chosen: chosen == Some(i),
        })
        .collect()
}

pub(crate) fn list(app: &AppHandle, pref: &str) -> Vec<DisplayChoice> {
    let primary = app
        .primary_monitor()
        .ok()
        .flatten()
        .map(|m| DisplayId::of(&m));
    let ids: Vec<DisplayId> = app
        .available_monitors()
        .unwrap_or_default()
        .iter()
        .map(DisplayId::of)
        .collect();
    choices(&ids, primary.as_ref(), pref, &monitor_names())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(name: &str, x: i32, y: i32, w: i32, h: i32) -> DisplayId {
        DisplayId {
            name: name.into(),
            x,
            y,
            w,
            h,
        }
    }

    #[test]
    fn a_display_is_found_again_after_changes() {
        let dell = d("DELL U2720Q", 1920, 0, 2560, 1440);
        let lap = d("eDP-1", 0, 0, 1920, 1200);
        let key = dell.key();
        assert_eq!(pick_display(&key, &[lap.clone(), dell.clone()]), Some(1));
        let moved = [
            d("eDP-1", 2560, 0, 1920, 1200),
            d("DELL U2720Q", 0, 0, 2560, 1440),
        ];
        assert_eq!(pick_display(&key, &moved), Some(1));
        let rescaled = [lap.clone(), d("DELL U2720Q", 1920, 0, 1920, 1080)];
        assert_eq!(pick_display(&key, &rescaled), Some(1));
        assert_eq!(pick_display(&key, &[lap]), None);
    }

    #[test]
    fn two_identical_monitors_are_told_apart_by_place() {
        let a = d("LG 27UL500", 0, 0, 1920, 1080);
        let b = d("LG 27UL500", 1920, 0, 1920, 1080);
        assert_eq!(pick_display(&b.key(), &[a.clone(), b.clone()]), Some(1));
        assert_eq!(pick_display(&a.key(), &[a, b]), Some(0));
    }

    #[test]
    fn preferences_saved_with_a_place_alone_still_match() {
        let lap = d("eDP-1", 0, 0, 1920, 1200);
        let ext = d("HDMI-1", 1920, 0, 1920, 1080);
        assert_eq!(
            pick_display("at:1920,0", &[lap.clone(), ext.clone()]),
            Some(1)
        );
        assert_eq!(pick_display("primary", &[lap, ext]), None);
        assert_eq!(pick_display("at:nonsense", &[]), None);
    }

    #[test]
    fn an_open_or_dragged_over_island_stays_where_it_is() {
        assert!(should_follow(true, 0.0, 32.0, false));
        assert!(should_follow(false, 32.0, 32.0, false));
        assert!(!should_follow(false, 160.0, 32.0, false));
        assert!(should_follow(false, 60.0, 60.0, false));
        assert!(!should_follow(true, 0.0, 32.0, true));
    }

    #[test]
    fn the_list_marks_the_display_a_saved_choice_still_points_at() {
        let lap = d("eDP-1", 0, 0, 1920, 1200);
        let ext = d("HDMI-1", 1920, 0, 1920, 1080);
        // Saved before the displays were rearranged.
        let saved = d("HDMI-1", -1920, 0, 1920, 1080).key();
        let list = choices(
            &[lap.clone(), ext.clone()],
            Some(&lap),
            &saved,
            &BTreeMap::new(),
        );
        assert_eq!(
            list.iter()
                .map(|c| (c.primary, c.chosen))
                .collect::<Vec<_>>(),
            [(true, false), (false, true)]
        );
        assert!(choices(&[lap, ext], None, "primary", &BTreeMap::new())
            .iter()
            .all(|c| !c.chosen));
    }

    #[test]
    fn a_display_reads_without_a_long_dash() {
        assert_eq!(
            label(2, &d("x", -1920, 0, 1920, 1080), &BTreeMap::new()),
            "Display 2 - 1920 x 1080 at -1920, 0"
        );
    }

    #[test]
    fn a_monitor_goes_by_its_own_name_where_it_has_one() {
        let names = [("one".to_owned(), "DELL U2720Q".to_owned())].into();
        assert_eq!(
            label(1, &d("one", 0, 0, 2560, 1440), &names),
            "DELL U2720Q - 2560 x 1440 at 0, 0"
        );
        assert_eq!(
            label(2, &d("two", 0, 0, 800, 600), &names),
            "Display 2 - 800 x 600 at 0, 0"
        );
    }
}
