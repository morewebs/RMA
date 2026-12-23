use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tempfile::TempDir;

use super::disk::{Fence, Stop, StopOnDrop, real};
use super::search::{Glob, GlobFound, Grep, GrepFound};
use super::{FileTools, blocking};
use crate::paths::show;
use crate::result::{CallCtx, Outcome};
use crate::{Access, UndoError};

struct Desk {
    dir: TempDir,
    tools: FileTools,
}

impl Desk {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let tools = FileTools::new(Vec::new(), dir.path().join("none"));
        Self { dir, tools }
    }

    fn at(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn put(&self, name: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
        let path = self.at(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        path
    }

    fn bytes(&self, name: &str) -> Vec<u8> {
        fs::read(self.at(name)).unwrap()
    }

    async fn call(&self, agent: &str, tool: &str, args: Value) -> Outcome {
        let ctx = CallCtx {
            agent_id: agent.into(),
            client_id: agent.into(),
            start_in: self.dir.path().to_path_buf(),
        };
        self.tools.run(&ctx, tool, &args).await
    }

    async fn good(&self, tool: &str, args: Value) -> String {
        let outcome = self.call("a", tool, args).await;
        assert!(!outcome.failed, "{}", said(&outcome));
        said(&outcome)
    }

    async fn bad(&self, tool: &str, args: Value) -> String {
        let outcome = self.call("a", tool, args).await;
        assert!(outcome.failed, "{}", said(&outcome));
        assert!(outcome.change.is_none());
        said(&outcome)
    }
}

fn said(outcome: &Outcome) -> String {
    let parts: Vec<&str> = outcome
        .content
        .iter()
        .filter_map(|part| part["text"].as_str())
        .collect();
    parts.join("\n")
}

fn set_time(path: &Path, seconds_ago: u64) {
    let file = fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(std::time::SystemTime::now() - Duration::from_secs(seconds_ago))
        .unwrap();
}

fn link_dir(target: &Path, link: &Path) -> bool {
    #[cfg(unix)]
    return std::os::unix::fs::symlink(target, link).is_ok();
    // A junction needs no special right on Windows, unlike a symlink.
    #[cfg(windows)]
    Command::new("cmd")
        .args([
            "/c",
            "mklink",
            "/J",
            &show(link).replace('/', "\\"),
            &show(target),
        ])
        .output()
        .is_ok_and(|output| output.status.success())
}

fn git(dir: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args([
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

// Read

#[tokio::test]
async fn read_numbers_lines_and_says_how_to_go_on() {
    let desk = Desk::new();
    let all: String = (1..=2_500).map(|n| format!("line {n}\r\n")).collect();
    desk.put("a.txt", &all);
    let text = desk.good("Read", json!({ "file_path": "a.txt" })).await;
    assert!(
        text.starts_with("     1\tline 1\n     2\tline 2\n"),
        "{}",
        &text[..80]
    );
    assert!(text.contains("  2000\tline 2000\n") && !text.contains("line 2001\n"));
    assert!(text.contains("Lines 1 to 2000 of 2500. To continue, Read again with offset 2001."));
    let rest = desk
        .good(
            "Read",
            json!({ "path": "a.txt", "offset": "2499", "limit": 10 }),
        )
        .await;
    assert_eq!(rest, "  2499\tline 2499\n  2500\tline 2500\n");
    let past = desk
        .bad("Read", json!({ "file_path": "a.txt", "offset": 2501 }))
        .await;
    assert!(past.contains("2500 lines"), "{past}");
}

#[tokio::test]
async fn read_keeps_to_its_budget() {
    let desk = Desk::new();
    desk.put("long.txt", format!("{}\nend\n", "é".repeat(5_000)));
    let text = desk.good("Read", json!({ "file_path": "long.txt" })).await;
    assert_eq!(text.matches('é').count(), 2_000);
    assert!(
        text.contains("[line cut: 5000 characters in all]\n     2\tend\n"),
        "{}",
        &text[4_000..]
    );

    desk.put("wide.txt", format!("{}\n", "x".repeat(1_000)).repeat(100));
    let text = desk.good("Read", json!({ "file_path": "wide.txt" })).await;
    assert!(text.len() < 60_200, "{}", text.len());
    assert!(
        text.contains("Read again with offset 60."),
        "{}",
        &text[text.len() - 100..]
    );
}

#[tokio::test]
async fn read_answers_for_what_is_not_plain_text() {
    let desk = Desk::new();
    desk.put("empty.txt", "");
    desk.put("doc.pdf", b"%PDF-1.7\0\0\x01\x02");
    desk.put("dir/b.txt", "1");
    desk.put("dir/sub/c.txt", "1");
    assert!(
        desk.good("Read", json!({ "file_path": "empty.txt" }))
            .await
            .contains("is empty")
    );
    let pdf = desk.good("Read", json!({ "file_path": "doc.pdf" })).await;
    assert!(pdf.contains("PDF document, 12 bytes"), "{pdf}");
    let folder = desk.good("Read", json!({ "file_path": "dir" })).await;
    assert!(
        folder.contains("is a folder with 2 entries:\nsub/\nb.txt  (1 byte)"),
        "{folder}"
    );
}

#[tokio::test]
async fn read_suggests_names_for_a_missing_file() {
    let desk = Desk::new();
    desk.put("src/config.ts", "x");
    desk.put("packages/app/lib/deep.rs", "x");
    let near = desk
        .bad("Read", json!({ "file_path": "src/confg.ts" }))
        .await;
    assert!(
        near.contains(&show(&desk.at("src").join("config.ts"))),
        "{near}"
    );
    let ending = desk
        .bad("Read", json!({ "file_path": "src/config.js" }))
        .await;
    assert!(ending.contains("config.ts"), "{ending}");
    let deep = desk
        .bad("Read", json!({ "file_path": "lib/deep.rs" }))
        .await;
    assert!(
        deep.contains("packages") && deep.contains("deep.rs"),
        "{deep}"
    );
}

#[tokio::test]
async fn pictures_come_small_enough() {
    let desk = Desk::new();
    // Noise does not compress, so this needs both scaling and JPEG.
    let mut seed = 7_u32;
    let noise = image::RgbImage::from_fn(2_400, 1_200, |_, _| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        image::Rgb([(seed >> 24) as u8, (seed >> 16) as u8, (seed >> 8) as u8])
    });
    noise.save(desk.at("big.png")).unwrap();
    image::RgbImage::new(20, 10)
        .save(desk.at("small.png"))
        .unwrap();

    let decode = |outcome: &Outcome| {
        use base64::Engine as _;
        let data = outcome.content[1]["data"].as_str().unwrap();
        base64::engine::general_purpose::STANDARD
            .decode(data)
            .unwrap()
    };
    let big = desk
        .call("a", "Read", json!({ "file_path": "big.png" }))
        .await;
    let bytes = decode(&big);
    assert!(bytes.len() <= 700 * 1024);
    let shown = image::load_from_memory(&bytes).unwrap();
    assert!(shown.width() <= 1_568 && shown.width() == shown.height() * 2);
    assert_eq!(big.content[1]["mimeType"], "image/jpeg");
    assert!(said(&big).contains("2400 x 1200, shown at"));

    let small = desk
        .call("a", "Read", json!({ "file_path": "small.png" }))
        .await;
    assert_eq!(decode(&small), desk.bytes("small.png"));
    desk.put("broken.png", b"\x89PNG\r\n\x1a\nnope");
    assert!(
        desk.bad("Read", json!({ "file_path": "broken.png" }))
            .await
            .contains("could not be decoded")
    );
}

#[tokio::test]
async fn notebooks_read_as_cells() {
    let desk = Desk::new();
    let book = json!({ "cells": [
        { "cell_type": "markdown", "source": ["# Title\n", "text"] },
        { "cell_type": "code", "source": "1/0", "outputs": [
            { "output_type": "stream", "text": ["hello\n"] },
            { "output_type": "error", "ename": "ZeroDivisionError", "evalue": "division by zero" },
        ] },
    ] });
    desk.put("n.ipynb", book.to_string());
    let text = desk.good("Read", json!({ "file_path": "n.ipynb" })).await;
    assert!(
        text.contains("<cell 1 markdown>\n# Title\ntext\n"),
        "{text}"
    );
    assert!(
        text.contains("<output>\nhello\n<output>\nZeroDivisionError: division by zero"),
        "{text}"
    );
    let raw = desk
        .good("Read", json!({ "file_path": "n.ipynb", "offset": 1 }))
        .await;
    assert!(raw.contains("\"cell_type\""), "{raw}");
}

#[tokio::test]
async fn a_very_long_file_is_read_in_windows() {
    let desk = Desk::new();
    let line = format!("{}\n", "y".repeat(1_023));
    desk.put("huge.log", line.repeat(51 * 1024) + "the end");
    let text = desk
        .good(
            "Read",
            json!({ "file_path": "huge.log", "offset": 50_000, "limit": 2 }),
        )
        .await;
    assert!(
        text.starts_with(" 50000\tyyy") && text.contains("offset 50002"),
        "{}",
        &text[text.len() - 150..]
    );
    let end = desk
        .good("Read", json!({ "file_path": "huge.log", "offset": 52_225 }))
        .await;
    assert!(
        end.contains(" 52225\tthe end\n") && end.contains("This is its end"),
        "{end}"
    );
    let edit = json!({ "file_path": "huge.log", "old_string": "the end", "new_string": "x" });
    assert!(desk.bad("Edit", edit).await.contains("too large"));
}

// Write

#[tokio::test]
async fn write_makes_folders_and_guards_what_exists() {
    let desk = Desk::new();
    let made = desk
        .call(
            "a",
            "Write",
            json!({ "file_path": "x/y/z.txt", "content": "one\ntwo\n" }),
        )
        .await;
    assert_eq!(desk.bytes("x/y/z.txt"), b"one\ntwo\n");
    let change = made.change.unwrap();
    assert_eq!((change.before, change.added, change.removed), (None, 2, 0));

    // The one that wrote it may go on; another agent has not seen it.
    desk.good(
        "Write",
        json!({ "file_path": "x/y/z.txt", "content": "three\n" }),
    )
    .await;
    let blind = desk
        .call(
            "b",
            "Write",
            json!({ "file_path": "x/y/z.txt", "content": "b" }),
        )
        .await;
    assert!(
        blind.failed && said(&blind).contains("Read"),
        "{}",
        said(&blind)
    );
    assert_eq!(desk.bytes("x/y/z.txt"), b"three\n");

    desk.put("x/y/z.txt", "by hand");
    let stale = desk
        .bad("Write", json!({ "file_path": "x/y/z.txt", "content": "c" }))
        .await;
    assert!(
        stale.contains("has changed since you last read it"),
        "{stale}"
    );
    assert_eq!(desk.bytes("x/y/z.txt"), b"by hand");
    assert!(
        desk.bad("Write", json!({ "file_path": "x/y", "content": "c" }))
            .await
            .contains("is a folder")
    );
}

#[tokio::test]
async fn contents_decide_whether_a_file_changed() {
    let desk = Desk::new();
    let path = desk.put("a.txt", "same\n");
    desk.good("Read", json!({ "file_path": "a.txt", "limit": 1 }))
        .await;
    set_time(&path, 5_000);
    desk.good(
        "Edit",
        json!({ "file_path": "a.txt", "old_string": "same", "new_string": "SAME" }),
    )
    .await;
    // Same length and time, other contents.
    let time = fs::metadata(&path).unwrap().modified().unwrap();
    fs::write(&path, "sAmE\n").unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(time)
        .unwrap();
    let stale = desk
        .bad("Write", json!({ "file_path": "a.txt", "content": "x\n" }))
        .await;
    assert!(stale.contains("has changed"), "{stale}");
}

#[tokio::test]
async fn encoding_and_line_ends_survive_changes() {
    let desk = Desk::new();
    let utf16 = |text: &str| -> Vec<u8> {
        let units = std::iter::once(0xFEFF).chain(text.encode_utf16());
        units.flat_map(u16::to_le_bytes).collect()
    };
    desk.put("bom.txt", b"\xEF\xBB\xBFone\r\ntwo\r\n");
    desk.put("wide.txt", utf16("one\r\ntwo\r\n"));
    desk.put("old.txt", b"caf\xE9\r\none\r\n");
    for name in ["bom.txt", "wide.txt", "old.txt"] {
        desk.good("Read", json!({ "file_path": name })).await;
        desk.good(
            "Edit",
            json!({ "file_path": name, "old_string": "one\n", "new_string": "1\nü\n" }),
        )
        .await;
    }
    assert_eq!(
        desk.bytes("bom.txt"),
        "\u{feff}1\r\nü\r\ntwo\r\n".as_bytes()
    );
    assert_eq!(desk.bytes("wide.txt"), utf16("1\r\nü\r\ntwo\r\n"));
    assert_eq!(desk.bytes("old.txt"), b"caf\xE9\r\n1\r\n\xFC\r\n");

    desk.good(
        "Write",
        json!({ "file_path": "bom.txt", "content": "a\nb\n" }),
    )
    .await;
    assert_eq!(desk.bytes("bom.txt"), b"\xEF\xBB\xBFa\r\nb\r\n");
    let odd = desk
        .bad(
            "Edit",
            json!({ "file_path": "old.txt", "old_string": "1", "new_string": "漢" }),
        )
        .await;
    assert!(odd.contains("Windows-1252"), "{odd}");
    assert_eq!(desk.bytes("old.txt"), b"caf\xE9\r\n1\r\n\xFC\r\n");
}

#[tokio::test]
async fn json_has_to_come_as_text() {
    let desk = Desk::new();
    for content in [json!({ "name": "x", "exports": {} }), json!([1, 2])] {
        let why = desk
            .bad(
                "Write",
                json!({ "file_path": "package.json", "content": content }),
            )
            .await;
        assert!(why.contains("exact text as a string"), "{why}");
        assert!(!desk.at("package.json").exists());
    }
    let text = "{ \"b\": 1, \"a\": 2 }";
    desk.good(
        "Write",
        json!({ "file_path": "package.json", "content": text }),
    )
    .await;
    assert_eq!(desk.bytes("package.json"), text.as_bytes());
}

#[cfg(windows)]
#[tokio::test]
async fn changes_and_undo_keep_a_files_own_permissions() {
    let desk = Desk::new();
    let path = desk.put("secrets.env", "key=1\n");
    let icacls = |args: &[&str]| {
        let output = Command::new("icacls")
            .arg(&path)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    icacls(&["/inheritance:r", "/grant:r", "*S-1-1-0:F"]);
    let own = icacls(&[]);
    assert!(!own.contains("(I)"), "{own}");
    desk.good(
        "Edit",
        json!({ "file_path": "secrets.env", "old_string": "1", "new_string": "2" }),
    )
    .await;
    assert_eq!(icacls(&[]), own);
    let undone = desk.tools.undo(&path, Some(b"key=1\n"), b"key=2\n").await;
    undone.unwrap();
    assert_eq!(desk.bytes("secrets.env"), b"key=1\n");
    assert_eq!(icacls(&[]), own);
}

// Edit

#[tokio::test]
async fn edit_shows_the_change_and_allows_the_next_one() {
    let desk = Desk::new();
    desk.put("a.rs", "a\nb\nc\nd\ne\nf\ng\nh\ni\n");
    // The text may have come from Grep, so no Read is asked for.
    let done = desk
        .call(
            "a",
            "Edit",
            json!({ "file_path": "a.rs", "old_string": "e", "new_string": "E\nE2" }),
        )
        .await;
    let text = said(&done);
    assert!(text.contains("(+2 -1 lines)"), "{text}");
    assert!(text.ends_with("     2\tb\n     3\tc\n     4\td\n     5\tE\n     6\tE2\n     7\tf\n     8\tg\n     9\th\n"), "{text}");
    let change = done.change.unwrap();
    assert_eq!((change.added, change.removed), (2, 1));
    assert_eq!(change.before.unwrap(), b"a\nb\nc\nd\ne\nf\ng\nh\ni\n");
    assert_eq!(change.after, desk.bytes("a.rs"));
    desk.good(
        "Edit",
        json!({ "file_path": "a.rs", "old_string": "E2\n", "new_string": "" }),
    )
    .await;
    assert_eq!(desk.bytes("a.rs"), b"a\nb\nc\nd\nE\nf\ng\nh\ni\n");
}

#[tokio::test]
async fn an_edit_is_not_a_read() {
    let desk = Desk::new();
    let write = json!({ "file_path": "a.txt", "content": "all new\n" });
    let edit = |old: &str, new: &str| json!({ "file_path": "a.txt", "old_string": old, "new_string": new });
    desk.put("a.txt", "one\ntwo\nthree\n");

    // Never read: the edit goes through, replacing the whole file does not.
    desk.good("Edit", edit("two", "2")).await;
    let blind = desk.bad("Write", write.clone()).await;
    assert!(blind.contains("before replacing it"), "{blind}");

    // Changed since: the edit goes through and says so.
    desk.good("Read", json!({ "file_path": "a.txt" })).await;
    desk.put("a.txt", "one\n2\nthree\nby hand\n");
    let told = desk.good("Edit", edit("three", "3")).await;
    assert!(told.contains("Something else had changed"), "{told}");
    assert_eq!(desk.bytes("a.txt"), b"one\n2\n3\nby hand\n");
    let stale = desk.bad("Write", write.clone()).await;
    assert!(stale.contains("has changed since"), "{stale}");

    // Read whole, then edited: the agent knows all of it.
    desk.good("Read", json!({ "file_path": "a.txt" })).await;
    let quiet = desk.good("Edit", edit("3", "three")).await;
    assert!(!quiet.contains("Something else"), "{quiet}");
    desk.good("Write", write).await;
    assert_eq!(desk.bytes("a.txt"), b"all new\n");
}

#[tokio::test]
async fn several_edits_are_all_or_none() {
    let desk = Desk::new();
    desk.put("a.txt", "one two\n");
    desk.good("Read", json!({ "file_path": "a.txt" })).await;
    let edits = json!([{ "old_string": "one", "new_string": "1" }, { "old_string": "three", "new_string": "3" }]);
    let error = desk
        .bad("Edit", json!({ "file_path": "a.txt", "edits": edits }))
        .await;
    assert!(
        error.contains("Edit 2 of 2") && error.contains("None of the edits were made"),
        "{error}"
    );
    assert_eq!(desk.bytes("a.txt"), b"one two\n");
}

#[tokio::test]
async fn edit_can_create_but_not_guess() {
    let desk = Desk::new();
    desk.put("name.txt", "x");
    let missing = desk
        .bad(
            "Edit",
            json!({ "file_path": "nam.txt", "old_string": "x", "new_string": "y" }),
        )
        .await;
    assert!(missing.contains("name.txt"), "{missing}");
    desk.good(
        "Edit",
        json!({ "file_path": "new.txt", "old_string": "", "new_string": "hi\n" }),
    )
    .await;
    assert_eq!(desk.bytes("new.txt"), b"hi\n");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_agents_on_one_file_lose_nothing() {
    let desk = std::sync::Arc::new(Desk::new());
    desk.put("shared.txt", "start\n");
    let work = |agent: &'static str| {
        let desk = desk.clone();
        async move {
            for n in 0..25 {
                loop {
                    desk.call(agent, "Read", json!({ "file_path": "shared.txt" }))
                        .await;
                    let edit = json!({ "file_path": "shared.txt", "old_string": "start\n", "new_string": format!("start\n{agent}{n}\n") });
                    let outcome = desk.call(agent, "Edit", edit).await;
                    if !outcome.failed {
                        break;
                    }
                    assert!(
                        said(&outcome).contains("has changed since"),
                        "{}",
                        said(&outcome)
                    );
                }
            }
        }
    };
    let (one, two) = (tokio::spawn(work("a")), tokio::spawn(work("b")));
    one.await.unwrap();
    two.await.unwrap();
    let text = String::from_utf8(desk.bytes("shared.txt")).unwrap();
    for agent in ["a", "b"] {
        for n in 0..25 {
            assert_eq!(
                text.lines()
                    .filter(|line| *line == format!("{agent}{n}"))
                    .count(),
                1
            );
        }
    }
    let names: Vec<_> = fs::read_dir(desk.dir.path()).unwrap().collect();
    assert_eq!(names.len(), 1, "{names:?}");
}

#[tokio::test]
async fn undo_only_when_the_file_is_as_the_agent_left_it() {
    let desk = Desk::new();
    let path = desk.put("a.txt", "new");
    desk.tools.undo(&path, Some(b"old"), b"new").await.unwrap();
    assert_eq!(desk.bytes("a.txt"), b"old");
    let late = desk.tools.undo(&path, Some(b"older"), b"new").await;
    assert!(matches!(late, Err(UndoError::ChangedSince)));
    desk.tools.undo(&path, None, b"old").await.unwrap();
    assert!(!path.exists());
    assert!(matches!(
        desk.tools.undo(&path, None, b"old").await,
        Err(UndoError::ChangedSince)
    ));
}

// Glob and Grep

#[tokio::test]
async fn glob_is_newest_first_and_leaves_out_what_git_does() {
    let desk = Desk::new();
    desk.put(".gitignore", "dist/\n");
    desk.put(".git/hooks.ts", "");
    desk.put("dist/built.js", "");
    for (name, age) in [
        ("src/old.ts", 300),
        ("src/deep/new.ts", 1),
        (".hidden/mid.ts", 100),
    ] {
        set_time(&desk.put(name, ""), age);
    }
    let path = |name: &str| name.replace('/', std::path::MAIN_SEPARATOR_STR);
    let found = desk.good("Glob", json!({ "pattern": "**/*.ts" })).await;
    let wanted = [
        path("src/deep/new.ts"),
        path(".hidden/mid.ts"),
        path("src/old.ts"),
    ];
    assert_eq!(found.lines().collect::<Vec<_>>(), wanted);
    assert_eq!(desk.good("Glob", json!({ "pattern": "*.ts" })).await, found);
    assert_eq!(
        desk.good("Glob", json!({ "pattern": "src/*.ts" }))
            .await
            .trim(),
        path("src/old.ts")
    );

    let whole = format!("{}/src/*.ts", show(desk.dir.path()));
    let absolute = desk.good("Glob", json!({ "pattern": whole })).await;
    assert_eq!(
        real(Path::new(absolute.trim())),
        real(&desk.at("src/old.ts"))
    );

    let ignored = desk.good("Glob", json!({ "pattern": "**/*.js" })).await;
    assert!(ignored.contains("No files found"), "{ignored}");
    assert!(
        ignored.contains("git ignores do match") && ignored.contains("built.js"),
        "{ignored}"
    );
    let inside = desk
        .good("Glob", json!({ "pattern": "**/*.js", "path": "dist" }))
        .await;
    assert_eq!(inside.trim(), path("dist/built.js"));
}

#[tokio::test]
async fn glob_stops_at_a_hundred() {
    let desk = Desk::new();
    for n in 0..130 {
        desk.put(&format!("{n}.txt"), "");
    }
    let found = desk.good("Glob", json!({ "pattern": "*.txt" })).await;
    assert_eq!(
        found.lines().filter(|line| line.ends_with(".txt")).count(),
        100
    );
    assert!(found.contains("The 100 newest of 130 files"), "{found}");
}

#[tokio::test]
async fn grep_answers_in_each_mode() {
    let desk = Desk::new();
    desk.put("a.rs", "one\nTwo\nthree\nfour\nfive\nsix\ntwo\n");
    desk.put("b.txt", "two two\r\nend\r\n");
    desk.put("c.bin", b"two\0two");
    let ask = |args: Value| desk.good("Grep", args);
    let files = ask(json!({ "pattern": "two" })).await;
    assert!(
        files.starts_with("Found 2 files\n") && !files.contains("c.bin"),
        "{files}"
    );
    let lines = ask(json!({ "pattern": "two", "output_mode": "content", "-i": "true" })).await;
    assert_eq!(lines, "a.rs:2:Two\na.rs:7:two\nb.txt:1:two two\n");
    let around = ask(json!({ "pattern": "two", "output_mode": "content", "-i": true, "-A": 1, "-B": 1, "glob": "*.rs" })).await;
    assert_eq!(
        around,
        "a.rs-1-one\na.rs:2:Two\na.rs-3-three\n--\na.rs-6-six\na.rs:7:two\n"
    );
    let one =
        ask(json!({ "pattern": "two$", "path": "b.txt", "output_mode": "content", "-n": false }))
            .await;
    assert_eq!(one, "two two\n");
    let count =
        ask(json!({ "pattern": "two", "-i": true, "output_mode": "count", "type": "rust" })).await;
    assert!(
        count.starts_with("a.rs:2\n") && count.contains("2 matching lines in 1 files"),
        "{count}"
    );
    let span =
        ask(json!({ "pattern": "one.*three", "multiline": true, "output_mode": "content" })).await;
    assert_eq!(span, "a.rs:1:one\na.rs:2:Two\na.rs:3:three\n");
    let cut = ask(json!({ "pattern": ".", "output_mode": "content", "head_limit": 3 })).await;
    assert_eq!(cut.lines().count(), 4);
    assert!(cut.contains("The first 3 of 9 lines"), "{cut}");
    assert!(
        ask(json!({ "pattern": "nowhere" }))
            .await
            .starts_with("No matches found")
    );
    assert!(
        ask(json!({ "pattern": "two", "glob": "*.zig" }))
            .await
            .contains("nothing was searched")
    );
    assert!(
        ask(json!({ "pattern": "two", "path": "c.bin" }))
            .await
            .contains("binary")
    );
    let wrong = desk.bad("Grep", json!({ "pattern": "call(" })).await;
    assert!(wrong.contains(r"use: call\("), "{wrong}");
}

#[tokio::test]
async fn grep_respects_gitignore_even_when_the_glob_fits() {
    let desk = Desk::new();
    desk.put(".gitignore", "out/\n*.log\n");
    desk.put("out/a.js", "needle");
    desk.put("b.log", "needle");
    desk.put("c.js", "needle");
    let found = desk
        .good("Grep", json!({ "pattern": "needle", "glob": "**/*" }))
        .await;
    assert_eq!(found, "Found 1 file\nc.js\n");
}

#[tokio::test]
async fn grep_skips_a_folder_that_a_glob_leaves_out() {
    let desk = Desk::new();
    desk.put("vendor/a/b.js", "needle");
    desk.put("src/vendor/c.js", "needle");
    desk.put("dist/d.js", "needle");
    desk.put("src/e.js", "needle");
    desk.put("src/f.txt", "needle");
    let ask = |glob: &str, path: &str| {
        let args =
            json!({ "pattern": "needle", "glob": glob, "path": path, "output_mode": "count" });
        let desk = &desk;
        async move { desk.good("Grep", args).await.replace('\\', "/") }
    };
    let found = ask("!vendor", ".").await;
    assert!(
        !found.contains("vendor") && found.contains("dist/d.js") && found.contains("src/f.txt"),
        "{found}"
    );
    let found = ask("*.js,!vendor,!dist/", ".").await;
    assert!(
        found.contains("in 1 files") && found.contains("src/e.js:1"),
        "{found}"
    );
    // The folder that was asked for is searched, whatever its name.
    let found = ask("!vendor", "vendor").await;
    assert!(found.contains("a/b.js:1"), "{found}");
}

#[tokio::test]
async fn grep_spans_lines_whatever_ends_them() {
    let desk = Desk::new();
    desk.put("dos.js", "x\r\nfoo() {\r\n  bar();\r\n}\r\n");
    let utf16 = "\u{feff}foo() {\r\n  bar();\r\n}\r\n".encode_utf16();
    let utf16: Vec<u8> = utf16.flat_map(u16::to_le_bytes).collect();
    desk.put("wide.js", utf16);
    let ask = |pattern: &str, path: &str| {
        let args = json!({ "pattern": pattern, "path": path, "multiline": true, "output_mode": "content" });
        let desk = &desk;
        async move { desk.good("Grep", args).await }
    };
    for pattern in [
        r"foo\(\) \{\n  bar",
        r"foo\(\) \{\r\n  bar",
        r"foo\(\) \{\r?\n  bar",
        r"\{$\s+bar",
        r"foo.*bar",
    ] {
        let dos = ask(pattern, "dos.js").await;
        assert_eq!(dos, "2:foo() {\n3:  bar();\n", "{pattern}");
        let wide = ask(pattern, "wide.js").await;
        assert_eq!(wide, "1:foo() {\n2:  bar();\n", "{pattern}");
    }
}

#[tokio::test]
async fn grep_for_line_ends_tells_them_apart() {
    let desk = Desk::new();
    desk.put("dos.txt", "a\r\nb\r\n");
    desk.put("unix.txt", "a\nb\n");
    let wide = "\u{feff}a\r\nb\r\n".encode_utf16();
    desk.put(
        "wide.txt",
        wide.flat_map(u16::to_le_bytes).collect::<Vec<u8>>(),
    );
    for pattern in [r"\r\n", "\r\n"] {
        let found = desk.good("Grep", json!({ "pattern": pattern })).await;
        assert!(
            found.contains("dos.txt") && found.contains("wide.txt") && !found.contains("unix.txt"),
            "{pattern:?}: {found}"
        );
    }
    let found = desk.good("Grep", json!({ "pattern": r"\n" })).await;
    assert!(found.contains("Found 3 files"), "{found}");
    let args = json!({ "pattern": r"\r\n", "path": "dos.txt", "output_mode": "content" });
    assert_eq!(desk.good("Grep", args).await, "1:a\n2:b\n");
}

#[tokio::test]
async fn grep_stays_within_its_budget() {
    let desk = Desk::new();
    desk.put(
        "a.txt",
        format!("{}needle{}\n", "x".repeat(9_000), "y".repeat(9_000)).repeat(200),
    );
    let found = desk
        .good(
            "Grep",
            json!({ "pattern": "needle", "output_mode": "content", "head_limit": 0 }),
        )
        .await;
    assert!(found.len() < 31_000, "{}", found.len());
    assert!(found.lines().next().unwrap().contains("needle"));
    assert!(
        found.contains("of 200 lines"),
        "{}",
        &found[found.len() - 200..]
    );
}

#[test]
fn a_search_out_of_time_or_not_wanted_says_it_was_cut() {
    let desk = Desk::new();
    desk.put("a.txt", "x");
    let stop = Stop::default();
    drop(StopOnDrop(stop.clone()));
    let fence = Fence::new(&[], Path::new("none"));
    let glob = Glob::new(&json!({ "pattern": "**" }), desk.dir.path()).unwrap();
    let found = Mutex::new(GlobFound::default());
    glob.run(&fence, &stop, &found);
    assert!(glob.answer(&found).contains("stopped before it was done"));
    let grep = Grep::new(&json!({ "pattern": "x" }), desk.dir.path()).unwrap();
    let found = Mutex::new(GrepFound::default());
    grep.run(&fence, &stop, &found).unwrap();
    assert!(grep.answer(&found).contains("stopped before it was done"));
}

#[tokio::test]
async fn work_ends_when_the_call_is_dropped() {
    let (tell, told) = std::sync::mpsc::channel();
    let call = blocking(Duration::from_secs(60), move |stop| {
        let since = Instant::now();
        while !stop.is_set() && since.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(5));
        }
        tell.send(stop.is_set()).unwrap();
    });
    assert!(
        tokio::time::timeout(Duration::from_millis(50), call)
            .await
            .is_err()
    );
    assert!(told.recv_timeout(Duration::from_secs(5)).unwrap());
}

// Private folders

#[tokio::test]
async fn private_folders_stay_closed() {
    let dir = tempfile::tempdir().unwrap();
    // Not named "private": a Mac's own temp folder is under /private.
    let vault = dir.path().join("work").join("vault");
    let tools = FileTools::new(vec![vault.clone()], vault.join("logs"));
    let desk = Desk { dir, tools };
    // Made after the tools began, as on a first run.
    desk.put("work/vault/token.json", "secret");
    desk.put("work/vault/logs/1.log", "secret log");
    desk.put("work/open.txt", "secret plan");
    assert!(link_dir(&vault, &desk.at("work/link")));

    let mut ways = vec![
        "work/vault/token.json",
        "work/link/token.json",
        "work/open/../vault/token.json",
        "work/vault/new.json",
        "work/vault",
    ];
    if cfg!(windows) {
        ways.extend([
            r"WORK\VAULT\TOKEN.JSON",
            "work/vault/token.json::$DATA",
            "work/vault./token.json",
        ]);
    }
    for way in ways {
        for (tool, args) in [
            ("Read", json!({ "file_path": way })),
            ("Write", json!({ "file_path": way, "content": "x" })),
            (
                "Edit",
                json!({ "file_path": way, "old_string": "", "new_string": "x" }),
            ),
            ("Grep", json!({ "pattern": "s", "path": way })),
            ("Glob", json!({ "pattern": "*", "path": way })),
            ("OpenProject", json!({ "path": way })),
        ] {
            let text = desk.bad(tool, args).await;
            assert!(!text.contains("secret"), "{tool} {way}: {text}");
        }
    }
    assert_eq!(desk.bytes("work/vault/token.json"), b"secret");
    assert!(!desk.at("work/vault/new.json").exists());

    let log = desk
        .good("Read", json!({ "file_path": "work/vault/logs/1.log" }))
        .await;
    assert!(log.contains("secret log"));
    assert!(
        desk.good(
            "Grep",
            json!({ "pattern": "secret", "path": "work/vault/logs" })
        )
        .await
        .contains("1.log")
    );
    for (tool, args) in [
        ("Grep", json!({ "pattern": "secret" })),
        ("Glob", json!({ "pattern": "**/*" })),
        ("OpenProject", json!({ "path": "work" })),
        ("Read", json!({ "file_path": "work" })),
    ] {
        let text = desk.good(tool, args).await;
        assert!(
            text.contains("open.txt") && !text.contains("vault"),
            "{tool}: {text}"
        );
    }
    let hint = desk.bad("Read", json!({ "file_path": "work/vaul" })).await;
    assert!(!hint.contains("vault"), "{hint}");
}

// Projects

#[tokio::test]
async fn open_project_tells_the_whole_story() {
    let desk = Desk::new();
    let root = desk.at("proj");
    desk.put(
        "proj/AGENTS.md",
        "Use tabs. See @docs/style.md and @../outside.md",
    );
    desk.put(
        "proj/CLAUDE.md",
        "Use tabs. See @docs/style.md and @../outside.md",
    );
    desk.put("proj/docs/style.md", "Style words.");
    desk.put("outside.md", "Outside words.");
    desk.put(
        "proj/package.json",
        r#"{ "scripts": { "build": "x", "test": "y" } }"#,
    );
    desk.put("proj/app/CLAUDE.local.md", "Local words.");
    desk.put("proj/app/main.py", "x");
    desk.put("proj/.gitignore", "node_modules\n");
    desk.put("proj/node_modules/m/index.js", "");
    desk.put(
        "proj/.claude/skills/ship/SKILL.md",
        "---\nname: ship\ndescription: Ships it.\n---\n",
    );
    git(&root, &["init", "-q", "-b", "trunk"]);
    git(&root, &["add", "."]);
    git(&root, &["commit", "-q", "-m", "First things"]);
    desk.put("proj/app/main.py", "y");

    let text = desk
        .good("OpenProject", json!({ "path": "proj/app/main.py" }))
        .await;
    for part in [
        "Git: branch trunk\n",
        " M app/main.py",
        "First things",
        "package.json (npm): build, test",
        "app/: ",
        "- ship: Ships it.",
        "Style words.",
    ] {
        assert!(text.contains(part), "{part} is not in:\n{text}");
    }
    assert_eq!(text.matches("Use tabs.").count(), 1, "{text}");
    for part in ["Outside words", "node_modules", "Local words"] {
        assert!(!text.contains(part), "{part} is in:\n{text}");
    }

    // The rest of the project's rules come when the agent goes further in.
    let first = desk
        .good("Read", json!({ "file_path": "proj/app/main.py" }))
        .await;
    assert!(
        first.contains("Local words.") && !first.contains("Use tabs."),
        "{first}"
    );
    let second = desk
        .good("Read", json!({ "file_path": "proj/app/main.py" }))
        .await;
    assert!(!second.contains("project-instructions"), "{second}");
    let again = desk
        .good("OpenProject", json!({ "path": "proj/app" }))
        .await;
    assert!(
        again.contains("Use tabs.") && again.contains("Local words."),
        "{again}"
    );
    assert!(again.contains("Part of: "), "{again}");
}

#[tokio::test]
async fn imports_stay_inside_the_project_by_name() {
    let desk = Desk::new();
    let whole = show(&real(desk.dir.path()).join("proj").join("whole.md"));
    desk.put("proj/whole.md", "Whole words.");
    desk.put("proj/docs/near.md", "Near words.");
    desk.put("outside.md", "Outside words.");
    // The addresses are set aside for examples, so nothing answers there. That
    // they are not asked shows in the time: a server that is missing keeps
    // Windows waiting longer than rules may take.
    desk.put(
        "proj/CLAUDE.md",
        format!(
            "Top words. @\\\\192.0.2.1\\s\\x @//192.0.2.2/s/x @\\\\?\\UNC\\192.0.2.3\\s\\x @docs/../../outside.md @docs/../docs/near.md @{whole}"
        ),
    );
    let rules = desk.tools.rules_for("a", &desk.at("proj")).await.unwrap();
    for part in ["Top words.", "Near words.", "Whole words."] {
        assert!(rules.contains(part), "{part} is not in:\n{rules}");
    }
    assert!(!rules.contains("Outside words."), "{rules}");
}

#[tokio::test]
async fn rules_come_once_to_each_agent() {
    let desk = Desk::new();
    desk.put("proj/AGENTS.md", "The rule.");
    desk.put("proj/CLAUDE.md", "The rule.");
    desk.put("proj/a.txt", "x");
    let read = json!({ "file_path": "proj/a.txt" });
    let first = desk.call("a", "Read", read.clone()).await;
    assert_eq!(first.content.len(), 2);
    assert!(
        first.content[1]["text"]
            .as_str()
            .unwrap()
            .starts_with("<project-instructions>")
    );
    assert_eq!(
        desk.call("a", "Glob", json!({ "pattern": "*", "path": "proj" }))
            .await
            .content
            .len(),
        1
    );
    assert_eq!(desk.call("b", "Read", read).await.content.len(), 2);
    assert!(
        desk.tools
            .rules_for("c", &desk.at("proj"))
            .await
            .unwrap()
            .contains("The rule.")
    );
    assert!(desk.tools.rules_for("c", &desk.at("proj")).await.is_none());
    // Reading the rules themselves is enough.
    desk.call("d", "Read", json!({ "file_path": "proj/AGENTS.md" }))
        .await;
    assert_eq!(
        desk.call("d", "Read", json!({ "file_path": "proj/a.txt" }))
            .await
            .content
            .len(),
        1
    );
}

#[tokio::test]
async fn long_rules_are_cut_with_a_pointer() {
    let desk = Desk::new();
    desk.put("proj/AGENTS.md", "r".repeat(30_000));
    let text = desk.good("OpenProject", json!({ "path": "proj" })).await;
    assert!(text.len() < 25_500, "{}", text.len());
    assert!(text.contains("Read the file for the rest"));
}

#[tokio::test]
async fn a_folder_that_is_no_project_still_opens() {
    let desk = Desk::new();
    desk.put("notes.txt", "x");
    let text = desk.good("OpenProject", json!({})).await;
    assert!(
        text.contains("not a repository") && text.contains("notes.txt"),
        "{text}"
    );
}

// The catalog

#[test]
fn listings_follow_the_access_level() {
    let names = |access| -> Vec<String> {
        FileTools::listings(Path::new("/start"), access)
            .iter()
            .map(|tool| tool["name"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(names(Access::Read), ["OpenProject", "Read", "Glob", "Grep"]);
    assert_eq!(
        names(Access::Edit),
        ["OpenProject", "Read", "Glob", "Grep", "Write", "Edit"]
    );
    for tool in FileTools::listings(Path::new("/start"), Access::Full) {
        let about = tool["description"].as_str().unwrap();
        assert!(
            about.contains("on the user's computer") && about.contains("/start"),
            "{about}"
        );
        assert!(FileTools::has(tool["name"].as_str().unwrap()));
        let changes = matches!(tool["name"].as_str(), Some("Write" | "Edit"));
        assert_eq!(tool["annotations"]["readOnlyHint"], !changes);
        assert_eq!(tool["annotations"]["destructiveHint"], changes);
    }
}

#[test]
fn summaries_never_fail() {
    let start = tempfile::tempdir().unwrap();
    let (text, path) = FileTools::summary("Read", &json!({ "path": "a.txt" }), start.path());
    assert_eq!(path.unwrap(), start.path().join("a.txt"));
    assert!(text.ends_with("a.txt"));
    assert_eq!(
        FileTools::summary("Edit", &json!(null), start.path()),
        (String::new(), None)
    );
    let (text, _) = FileTools::summary("Grep", &json!({ "pattern": "x+" }), start.path());
    assert_eq!(text, format!("x+ in {}", show(start.path())));
}
