//! The hosts in the user's SSH config: names, users and ports, and nothing
//! else. The config is read only when the user asks for the list; no key and
//! no other file in the folder is opened, and the list is not kept.

use std::path::{Path, PathBuf};

use serde::Serialize;

const MAX_FILE: u64 = 512 * 1024;
const MAX_FILES: usize = 200;
const MAX_DEPTH: usize = 8;
const MAX_HOSTS: usize = 500;

/// Places that take code over SSH, not machines to work on.
const CODE_HOSTS: &[&str] = &[
    "github.com",
    "ssh.github.com",
    "gitlab.com",
    "altssh.gitlab.com",
    "bitbucket.org",
    "ssh.dev.azure.com",
    "codeberg.org",
    "git.sr.ht",
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Host {
    pub name: String,
    /// user@host:port, as people read it.
    pub address: String,
}

/// The user's `~/.ssh`.
pub(super) struct SshFolder {
    pub dir: PathBuf,
    /// Every file opened in it, for the test that says when that happens.
    #[cfg(test)]
    pub opened: std::sync::Mutex<Vec<PathBuf>>,
}

impl SshFolder {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            #[cfg(test)]
            opened: Default::default(),
        }
    }

    fn read(&self, path: &Path) -> std::io::Result<String> {
        #[cfg(test)]
        self.opened.lock().unwrap().push(path.to_path_buf());
        if std::fs::metadata(path)?.len() > MAX_FILE {
            return Err(std::io::Error::other("it is too large"));
        }
        Ok(String::from_utf8_lossy(&std::fs::read(path)?).into_owned())
    }

    /// The hosts the config names, in its order. No config is no hosts.
    pub fn hosts(&self) -> std::io::Result<Vec<Host>> {
        let mut reader = Reader {
            folder: self,
            blocks: vec![Block::default()],
            files: 0,
        };
        match reader.file(&self.dir.join("config"), 0) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            other => other?,
        }
        Ok(listed(&reader.blocks))
    }

    /// Keeps a key the user confirmed, where their own ssh looks for it.
    pub fn remember(&self, lines: &str) -> std::io::Result<()> {
        use std::io::{Read, Seek, SeekFrom, Write};
        #[cfg(test)]
        self.opened
            .lock()
            .unwrap()
            .push(self.dir.join("known_hosts"));
        let mut folder = std::fs::DirBuilder::new();
        folder.recursive(true);
        let mut options = std::fs::OpenOptions::new();
        options.read(true).append(true).create(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
            folder.mode(0o700);
            options.mode(0o600);
        }
        folder.create(&self.dir)?;
        let mut file = options.open(self.dir.join("known_hosts"))?;
        let mut ends_open = false;
        if file.seek(SeekFrom::End(0))? > 0 {
            file.seek(SeekFrom::End(-1))?;
            let mut last = [0u8; 1];
            file.read_exact(&mut last)?;
            ends_open = last[0] != b'\n';
        }
        let mut text = String::new();
        if ends_open {
            text.push('\n');
        }
        text.push_str(lines.trim_end());
        text.push('\n');
        file.write_all(text.as_bytes())
    }
}

/// The settings under one `Host` line. The first block is what stands above
/// any, and goes for every host.
#[derive(Clone, Default)]
struct Block {
    /// None: every host.
    patterns: Option<Vec<String>>,
    host_name: Option<String>,
    user: Option<String>,
    port: Option<String>,
}

impl Block {
    fn is_for(&self, name: &str) -> bool {
        let Some(patterns) = &self.patterns else {
            return true;
        };
        let mut found = false;
        for pattern in patterns {
            match pattern.strip_prefix('!') {
                Some(not) if matches(not, name) => return false,
                Some(_) => {}
                None => found |= matches(pattern, name),
            }
        }
        found
    }

    fn under(patterns: Option<Vec<String>>) -> Self {
        Self {
            patterns,
            ..Self::default()
        }
    }
}

struct Reader<'a> {
    folder: &'a SshFolder,
    blocks: Vec<Block>,
    files: usize,
}

impl Reader<'_> {
    fn file(&mut self, path: &Path, depth: usize) -> std::io::Result<()> {
        self.files += 1;
        let text = self.folder.read(path)?;
        for line in text.lines() {
            let Some((key, values)) = setting(line) else {
                continue;
            };
            let first = values.first().cloned();
            let block = self.blocks.last_mut().expect("there is always a block");
            // ssh takes the first value it finds.
            match key.as_str() {
                "host" => self.blocks.push(Block::under(Some(values))),
                // Its conditions may run programs, so what it says is left out.
                "match" => self.blocks.push(Block::under(Some(Vec::new()))),
                "hostname" if block.host_name.is_none() => block.host_name = first,
                "user" if block.user.is_none() => block.user = first,
                "port" if block.port.is_none() => block.port = first,
                "include" if depth < MAX_DEPTH => {
                    let around = block.patterns.clone();
                    let files: Vec<PathBuf> = values
                        .iter()
                        .flat_map(|value| self.included(value))
                        .collect();
                    for file in files {
                        if self.files >= MAX_FILES {
                            break;
                        }
                        self.blocks.push(Block::under(around.clone()));
                        // ssh passes over one that it cannot read.
                        let _ = self.file(&file, depth + 1);
                    }
                    self.blocks.push(Block::under(around));
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// The files an `Include` names. The file name may hold `*` and `?`.
    fn included(&self, value: &str) -> Vec<PathBuf> {
        let home = self.folder.dir.parent().unwrap_or(&self.folder.dir);
        let path = match value.strip_prefix("~/").or(value.strip_prefix("~\\")) {
            Some(rest) => home.join(rest),
            None => self.folder.dir.join(value),
        };
        let name = path.file_name().map(|name| name.to_string_lossy());
        let (Some(name), Some(parent)) = (name, path.parent()) else {
            return Vec::new();
        };
        if !name.contains(['*', '?']) {
            return vec![path];
        }
        let mut files: Vec<PathBuf> = std::fs::read_dir(parent)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| {
                let entry = entry.file_name();
                let entry = entry.to_string_lossy();
                !entry.starts_with('.') && matches(&name, &entry)
            })
            .map(|entry| entry.path())
            .filter(|path| path.is_file())
            .collect();
        files.sort();
        files
    }
}

/// One line's keyword, in lowercase, and its values.
fn setting(line: &str) -> Option<(String, Vec<String>)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let end = line.find(|c: char| c.is_whitespace() || c == '=')?;
    let (key, rest) = line.split_at(end);
    let rest = rest.trim_start();
    let rest = rest.strip_prefix('=').unwrap_or(rest);
    let mut values = Vec::new();
    let (mut value, mut quoted, mut started) = (String::new(), false, false);
    for c in rest.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            '#' if !quoted && !started => break,
            c if c.is_whitespace() && !quoted => {
                if started {
                    values.push(std::mem::take(&mut value));
                    started = false;
                }
            }
            c => {
                value.push(c);
                started = true;
            }
        }
    }
    if started {
        values.push(value);
    }
    (!values.is_empty()).then(|| (key.to_ascii_lowercase(), values))
}

/// ssh's patterns: `*` is any run of characters, `?` is one.
fn matches(pattern: &str, name: &str) -> bool {
    let (pattern, name): (Vec<char>, Vec<char>) = (
        pattern.to_lowercase().chars().collect(),
        name.to_lowercase().chars().collect(),
    );
    let (mut p, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, n));
            p += 1;
        } else if p < pattern.len() && (pattern[p] == '?' || pattern[p] == name[n]) {
            p += 1;
            n += 1;
        } else if let Some((at, from)) = star {
            p = at + 1;
            n = from + 1;
            star = Some((at, from + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

fn listed(blocks: &[Block]) -> Vec<Host> {
    let mut hosts: Vec<Host> = Vec::new();
    let names = blocks
        .iter()
        .flat_map(|block| block.patterns.iter().flatten());
    for name in names {
        if name.contains(['*', '?', '!'])
            || super::ssh::Target::read(name).is_none()
            || hosts.iter().any(|host| host.name == *name)
        {
            continue;
        }
        let mut said = Block::default();
        for block in blocks.iter().filter(|block| block.is_for(name)) {
            said.host_name = said.host_name.or_else(|| block.host_name.clone());
            said.user = said.user.or_else(|| block.user.clone());
            said.port = said.port.or_else(|| block.port.clone());
        }
        let host = said
            .host_name
            .map_or_else(|| name.clone(), |host| host.replace("%h", name));
        let takes_code = CODE_HOSTS.contains(&host.to_ascii_lowercase().as_str());
        if takes_code || said.user.as_deref() == Some("git") {
            continue;
        }
        let mut address = host;
        let port = said.port.filter(|port| port != "22");
        if port.is_some() && address.contains(':') {
            address = format!("[{address}]");
        }
        if let Some(user) = said.user {
            address = format!("{user}@{address}");
        }
        if let Some(port) = port {
            address = format!("{address}:{port}");
        }
        hosts.push(Host {
            name: name.clone(),
            address,
        });
        if hosts.len() == MAX_HOSTS {
            break;
        }
    }
    hosts
}
