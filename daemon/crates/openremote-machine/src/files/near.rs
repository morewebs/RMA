//! Help for a path that is not there.

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use super::disk::{Fence, Stop, key, real};
use super::search::Walk;
use crate::paths::{home_dir, show};

/// Says that `path` is missing, with names it could have meant.
pub(super) fn missing(path: &Path, fence: &Fence, stop: &Stop) -> String {
    let mut text = format!("{} does not exist.", show(path));
    let Some(wanted) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
        return text;
    };
    let Some(folder) = path.ancestors().skip(1).find(|dir| dir.is_dir()) else {
        return text;
    };
    if path.parent() != Some(folder) {
        text.push_str(&format!(
            " The nearest folder that does is {}.",
            show(folder)
        ));
    }
    let place = real(folder);
    if fence.hides(&place) {
        return text;
    }
    let mut found: Vec<String> = Vec::new();
    // The part of the path that broke, looked for in the last good folder.
    let broke = path
        .strip_prefix(folder)
        .ok()
        .and_then(|rest| rest.components().next())
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut names: Vec<(f64, String)> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .take(5_000)
        .filter(|entry| !fence.hides(&place.join(entry.file_name())))
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .map(|name| (likeness(&name, &broke), name))
        .filter(|(score, _)| *score >= 0.55)
        .collect();
    names.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    found.extend(
        names
            .into_iter()
            .take(5)
            .map(|(_, name)| show(&folder.join(name))),
    );

    // The same name elsewhere below, as when a folder was left out.
    // Not across a whole home folder: what turns up there is unrelated.
    let wide = home_dir().is_some_and(|home| key(&real(&home)).starts_with(key(&place)));
    let walk = Walk::new(
        folder,
        fence,
        stop,
        Instant::now() + Duration::from_millis(500),
    );
    let most = if wide { 0 } else { 5 };
    let elsewhere = walk.first(most, |path| {
        path.file_name()
            .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case(&wanted))
    });
    found.extend(elsewhere.iter().map(|path| show(path)));

    let mut seen = HashSet::new();
    found.retain(|path| seen.insert(path.clone()));
    if !found.is_empty() {
        text.push_str(" Did you mean:\n");
        text.push_str(&found.join("\n"));
    }
    text
}

/// How alike two names are, from 0 to 1.
pub(super) fn likeness(a: &str, b: &str) -> f64 {
    let (a, b) = (a.to_lowercase(), b.to_lowercase());
    if a == b {
        return 1.0;
    }
    let stem = |name: &str| {
        name.rsplit_once('.')
            .map_or(name, |(stem, _)| stem)
            .to_string()
    };
    let same_stem = !stem(&a).is_empty() && stem(&a) == stem(&b);
    let pairs =
        |text: &str| -> Vec<(char, char)> { text.chars().zip(text.chars().skip(1)).collect() };
    let (left, mut right) = (pairs(&a), pairs(&b));
    let all = left.len() + right.len();
    if all == 0 {
        return 0.0;
    }
    let shared = left
        .iter()
        .filter(|pair| {
            let at = right.iter().position(|other| other == *pair);
            at.map(|at| right.swap_remove(at)).is_some()
        })
        .count();
    let score = (2 * shared) as f64 / all as f64;
    if same_stem { score.max(0.9) } else { score }
}
