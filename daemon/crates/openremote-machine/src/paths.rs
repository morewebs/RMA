use std::path::{Component, Path, PathBuf};

/// Turns a path as an agent writes it into an absolute one: `~`, `file://`,
/// `/c/Users` on Windows, either slash, and relative to `start_in`. The error
/// is text for the agent.
pub(crate) fn resolve(raw: &str, start_in: &Path) -> Result<PathBuf, String> {
    let raw = unquote(raw.trim());
    if raw.is_empty() {
        return Err(format!(
            "The path is empty. Give an absolute path, or one relative to {}.",
            show(start_in)
        ));
    }
    if raw.contains('\0') {
        return Err("The path contains a NUL character, which no file name can have.".into());
    }
    let from_url = match strip_file_scheme(raw) {
        Some(rest) => Some(file_url_path(rest)?),
        None => None,
    };
    let text = from_url.as_deref().unwrap_or(raw);

    if let Some(rest) = home_relative(text) {
        let home = home_dir().ok_or("The home folder of this computer's user is not known. Give an absolute path instead of ~.")?;
        let rest = rest.trim_start_matches(is_separator);
        return Ok(normalize(&home.join(native(rest))));
    }
    #[cfg(windows)]
    if let Some(path) = windows_form(text)? {
        return Ok(normalize(&path));
    }
    Ok(normalize(&start_in.join(native(text))))
}

/// How a path is shown to agents and the owner: no `\\?\` prefix.
pub(crate) fn show(path: &Path) -> String {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}");
    }
    text.strip_prefix(r"\\?\").unwrap_or(&text).to_string()
}

/// The user's home folder.
pub(crate) fn home_dir() -> Option<PathBuf> {
    let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

fn unquote(text: &str) -> &str {
    for quote in ['"', '\'', '`'] {
        let inner = text
            .strip_prefix(quote)
            .and_then(|rest| rest.strip_suffix(quote));
        if let Some(inner) = inner {
            return inner;
        }
    }
    text
}

fn is_separator(c: char) -> bool {
    c == '/' || (cfg!(windows) && c == '\\')
}

/// What follows `~`, when the path begins at the home folder. `~name` is a
/// file name here, not another user's home.
fn home_relative(text: &str) -> Option<&str> {
    let rest = text.strip_prefix('~')?;
    (rest.is_empty() || rest.starts_with(is_separator)).then_some(rest)
}

#[cfg(windows)]
fn native(text: &str) -> String {
    text.replace('/', "\\")
}

#[cfg(not(windows))]
fn native(text: &str) -> &str {
    text
}

fn strip_file_scheme(text: &str) -> Option<&str> {
    let scheme = text.get(..5)?;
    if !scheme.eq_ignore_ascii_case("file:") {
        return None;
    }
    let rest = &text[5..];
    rest.starts_with('/').then_some(rest)
}

/// The path of a `file:` URL, given what follows the scheme.
fn file_url_path(rest: &str) -> Result<String, String> {
    let path = match rest.strip_prefix("//") {
        Some(after) => {
            let after = match after.get(..10) {
                Some(host) if host.eq_ignore_ascii_case("localhost/") => &after[9..],
                _ => after,
            };
            if after.starts_with('/') || starts_with_drive(after) {
                after.to_string()
            } else if cfg!(windows) {
                format!("//{after}")
            } else {
                return Err(format!(
                    "file:{rest} names another computer. Give a path on this one."
                ));
            }
        }
        None => rest.to_string(),
    };
    let path = percent_decode(&path)?;
    if path.contains('\0') {
        return Err("The path contains a NUL character, which no file name can have.".into());
    }
    // file:///C:/x carries a slash before the drive.
    Ok(match path.strip_prefix('/') {
        Some(rest) if cfg!(windows) && starts_with_drive(rest) => rest.to_string(),
        _ => path,
    })
}

fn percent_decode(text: &str) -> Result<String, String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = (bytes[at] == b'%')
            .then(|| text.get(at + 1..at + 3))
            .flatten()
            .filter(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match hex {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| "The file:// address is not valid UTF-8.".to_string())
}

fn starts_with_drive(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// Path forms only Windows needs: drives, `\\?\`, shares, and the Unix-style
/// paths Git Bash prints. `None` leaves the path to the caller.
#[cfg(windows)]
fn windows_form(text: &str) -> Result<Option<PathBuf>, String> {
    let slashed = text.replace('\\', "/");
    if let Some(rest) = slashed.strip_prefix("//?/") {
        return Ok(Some(match rest.get(..4) {
            Some(unc) if unc.eq_ignore_ascii_case("UNC/") => {
                PathBuf::from(native(&format!("//{}", &rest[4..])))
            }
            _ => PathBuf::from(native(rest)),
        }));
    }
    if slashed.starts_with("//./") {
        return Err(format!("{text} is a device, not a file."));
    }
    if starts_with_drive(&slashed) {
        let (drive, rest) = slashed.split_at(2);
        return match rest {
            "" => Ok(Some(PathBuf::from(format!("{drive}\\")))),
            rest if rest.starts_with('/') => Ok(Some(PathBuf::from(native(&slashed)))),
            rest => Err(format!(
                "{text} is ambiguous. Write {drive}\\{} or a path without the drive.",
                native(rest)
            )),
        };
    }
    for prefix in ["/mnt/", "/cygdrive/", "/"] {
        let Some(rest) = slashed.strip_prefix(prefix) else {
            continue;
        };
        let (letter, tail) = rest.split_once('/').unwrap_or((rest, ""));
        if letter.len() == 1 && letter.as_bytes()[0].is_ascii_alphabetic() {
            let drive = letter.to_ascii_uppercase();
            return Ok(Some(PathBuf::from(format!("{drive}:\\{}", native(tail)))));
        }
    }
    // Git Bash keeps /tmp in the user's temp folder.
    if slashed == "/tmp" || slashed.starts_with("/tmp/") {
        let tail = slashed[4..].trim_start_matches('/');
        return Ok(Some(std::env::temp_dir().join(native(tail))));
    }
    Ok(None)
}

/// Removes `.` and `..` by name, without looking at the disk.
pub(crate) fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                }
            }
            part => out.push(part),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start() -> PathBuf {
        PathBuf::from(if cfg!(windows) {
            r"C:\work\app"
        } else {
            "/work/app"
        })
    }

    fn at(raw: &str) -> String {
        show(&resolve(raw, &start()).unwrap())
    }

    #[test]
    fn relative_paths_begin_at_the_start_folder() {
        assert_eq!(
            resolve("src/main.rs", &start()).unwrap(),
            start().join("src").join("main.rs")
        );
        assert_eq!(
            resolve("./a/../b.txt", &start()).unwrap(),
            start().join("b.txt")
        );
        assert_eq!(resolve(".", &start()).unwrap(), start());
        assert_eq!(
            resolve("  \"a b.txt\" ", &start()).unwrap(),
            start().join("a b.txt")
        );
    }

    #[test]
    fn climbing_above_the_root_stays_at_the_root() {
        let root = start().ancestors().last().unwrap().to_path_buf();
        assert_eq!(
            resolve("../../../../../x", &start()).unwrap(),
            root.join("x")
        );
    }

    #[test]
    fn home_is_expanded_only_as_a_whole_part() {
        let home = home_dir().unwrap();
        assert_eq!(resolve("~", &start()).unwrap(), home);
        assert_eq!(
            resolve("~/notes/a.md", &start()).unwrap(),
            home.join("notes").join("a.md")
        );
        assert_eq!(
            resolve("~backup", &start()).unwrap(),
            start().join("~backup")
        );
    }

    #[test]
    fn unusable_paths_say_what_to_give() {
        assert!(
            resolve("  ", &start())
                .unwrap_err()
                .contains(&show(&start()))
        );
        assert!(resolve("a\0b", &start()).unwrap_err().contains("NUL"));
        assert!(
            resolve("file:///a%00b", &start())
                .unwrap_err()
                .contains("NUL")
        );
    }

    #[test]
    fn show_drops_the_long_path_prefix() {
        assert_eq!(show(Path::new(r"\\?\C:\a\b")), r"C:\a\b");
        assert_eq!(show(Path::new(r"\\?\UNC\nas\share\a")), r"\\nas\share\a");
    }

    #[cfg(unix)]
    #[test]
    fn unix_forms() {
        assert_eq!(at("/etc/hosts"), "/etc/hosts");
        assert_eq!(at("file:///a%20b/c"), "/a b/c");
        assert_eq!(at("file://localhost/a"), "/a");
        assert_eq!(at(r"a\b"), r"/work/app/a\b");
        assert!(resolve("file://nas/a", &start()).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn windows_forms() {
        for raw in [
            r"C:\Users\me\a b.txt",
            "C:/Users/me/a b.txt",
            "/C/Users/me/a b.txt",
            "/mnt/C/Users/me/a b.txt",
            "/cygdrive/c/Users/me/a b.txt",
            "file:///C:/Users/me/a%20b.txt",
            "file://C:/Users/me/a%20b.txt",
            "FILE://localhost/C:/Users/me/a%20b.txt",
            r"\\?\C:\Users\me\a b.txt",
            r"C:\Users\.\me\x\..\a b.txt",
        ] {
            assert_eq!(at(raw), r"C:\Users\me\a b.txt", "{raw}");
        }
        assert_eq!(at("/d"), r"D:\");
        assert_eq!(at("D:"), r"D:\");
        assert_eq!(at("/opt/x"), r"C:\opt\x");
        assert_eq!(at(r"src\a.rs"), r"C:\work\app\src\a.rs");
        assert_eq!(at("//nas/share/a"), r"\\nas\share\a");
        assert_eq!(at(r"\\?\UNC\nas\share\a"), r"\\nas\share\a");
        assert_eq!(at("file://nas/share/a"), r"\\nas\share\a");
        assert_eq!(
            resolve("/tmp/x/y", &start()).unwrap(),
            normalize(&std::env::temp_dir().join("x").join("y"))
        );
        assert!(
            resolve("C:a.txt", &start())
                .unwrap_err()
                .contains(r"C:\a.txt")
        );
        assert!(
            resolve(r"\\.\pipe\x", &start())
                .unwrap_err()
                .contains("device")
        );
    }
}
