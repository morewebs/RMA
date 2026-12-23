use std::path::{Path, PathBuf};

/// Turns a path as an agent writes it into an absolute one: `~`, `file://`,
/// `/c/Users` on Windows, either slash, and relative to `start_in`. The error
/// is text for the agent.
pub(crate) fn resolve(raw: &str, start_in: &Path) -> Result<PathBuf, String> {
    let _ = (raw, start_in);
    todo!()
}

/// How a path is shown to agents and the owner: no `\\?\` prefix.
pub(crate) fn show(path: &Path) -> String {
    let _ = path;
    todo!()
}
