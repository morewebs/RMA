use std::fs;
use std::path::{Path, PathBuf};

use tempfile::TempDir;

use super::*;

struct Desk {
    dir: TempDir,
    files: Files,
}

impl Desk {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("rma/data")).unwrap();
        fs::write(dir.path().join("rma/data/key"), "secret").unwrap();
        fs::create_dir(dir.path().join("work")).unwrap();
        let files = Files::new(dir.path().join("rma/data"), Vec::new());
        Self { dir, files }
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

    fn names(&self, folder: &str) -> Vec<String> {
        let listing = self.files.list(&self.at(folder)).unwrap();
        let mut names: Vec<_> = listing.entries.into_iter().map(|e| e.name).collect();
        names.sort();
        names
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.at(name)).unwrap()
    }
}

fn code<T>(result: Result<T>) -> &'static str {
    result.err().expect("an error").code()
}

#[test]
fn a_folder_lists_what_is_in_it_and_never_rmas_own_data() {
    let desk = Desk::new();
    desk.put("work/a.txt", "12345");
    desk.put("work/.env", "");
    fs::create_dir(desk.at("work/src")).unwrap();
    let listing = desk.files.list(&desk.at("work")).unwrap();
    let find = |name: &str| listing.entries.iter().find(|e| e.name == name).unwrap();
    assert_eq!((find("a.txt").size, find("a.txt").folder), (5, false));
    assert!(find("a.txt").modified_ms > 0);
    assert!(find("src").folder && find(".env").hidden && !find("a.txt").hidden);
    assert!(desk.names("rma").is_empty(), "the data folder is not shown");
    assert_eq!(code(desk.files.list(&desk.at("rma/data"))), "refused");
    assert_eq!(code(desk.files.text(&desk.at("rma/data/key"))), "refused");
    assert_eq!(code(desk.files.list(&desk.at("gone"))), "missing");
    assert_eq!(code(desk.files.list(Path::new("work"))), "refused");
}

#[test]
fn nothing_carries_rmas_own_data_away() {
    let desk = Desk::new();
    let go = Progress::default();
    let rma = [desk.at("rma")];
    assert_eq!(
        code(desk.files.copy(&rma, &desk.at("work"), &go)),
        "refused"
    );
    assert_eq!(
        code(desk.files.relocate(&rma, &desk.at("work"), &go)),
        "refused"
    );
    assert_eq!(code(desk.files.delete(&rma, &go)), "refused");
    assert_eq!(code(desk.files.delete_for_good(&rma, &go)), "refused");
    assert_eq!(code(desk.files.rename(&desk.at("rma"), "mine")), "refused");
    assert_eq!(desk.read("rma/data/key"), "secret");
}

#[cfg(unix)]
#[test]
fn a_link_leads_no_way_into_rmas_data_and_is_itself_deleted() {
    let desk = Desk::new();
    desk.put("work/real/a.txt", "a");
    std::os::unix::fs::symlink(desk.at("rma/data"), desk.at("work/keys")).unwrap();
    std::os::unix::fs::symlink(desk.at("work/real"), desk.at("work/link")).unwrap();
    std::os::unix::fs::symlink("nowhere", desk.at("work/broken")).unwrap();
    assert_eq!(code(desk.files.list(&desk.at("work/keys"))), "refused");
    assert_eq!(code(desk.files.text(&desk.at("work/keys/key"))), "refused");
    // The link to RMA's data is not shown either.
    assert_eq!(desk.names("work"), ["broken", "link", "real"]);
    let go = Progress::default();
    desk.files
        .delete(&[desk.at("work/link"), desk.at("work/broken")], &go)
        .unwrap();
    assert_eq!(desk.read("work/real/a.txt"), "a");
    assert_eq!(desk.names("work"), ["real"]);
}

#[test]
fn a_save_is_refused_when_the_file_changed_and_keeps_its_encoding() {
    let desk = Desk::new();
    let path = desk.put("work/a.txt", b"\xEF\xBB\xBFone\r\ntwo\r\n");
    let opened = desk.files.text(&path).unwrap();
    let saved = desk
        .files
        .save(&path, "one\nmore\ntwo\n", Some(&opened.stamp))
        .unwrap();
    assert_eq!(
        fs::read(&path).unwrap(),
        b"\xEF\xBB\xBFone\r\nmore\r\ntwo\r\n"
    );
    assert_eq!(
        code(desk.files.save(&path, "mine", Some(&opened.stamp))),
        "changed"
    );
    assert_ne!(saved.stamp, opened.stamp);
    desk.files.save(&path, "mine", None).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"\xEF\xBB\xBFmine");
    desk.put("work/b.bin", b"a\0b");
    assert_eq!(code(desk.files.text(&desk.at("work/b.bin"))), "refused");
    fs::remove_file(&path).unwrap();
    assert_eq!(
        code(desk.files.save(&path, "x", Some(&saved.stamp))),
        "missing"
    );
}

#[test]
fn line_ends_stay_where_lines_did() {
    assert_eq!(
        with_line_ends("a\r\nb\nc\r\n", "a\nb\nX\nc\n"),
        "a\r\nb\nX\r\nc\r\n"
    );
    assert_eq!(with_line_ends("a\nb\n", "a\nc\n"), "a\nc\n");
    assert_eq!(with_line_ends("a\r\nb", "a\nb\n"), "a\r\nb\r\n");
    assert_eq!(with_line_ends("a\r\n", ""), "");
    assert_eq!(with_line_ends("a\r\na\r\n", "a\n"), "a\r\n");
}

#[test]
fn a_read_goes_on_only_in_the_same_file() {
    let desk = Desk::new();
    let path = desk.put("work/a.bin", b"0123456789");
    let at = desk.files.about(&path).unwrap().entry.modified_ms;
    assert_eq!(desk.files.read(&path, 4, 3, Some(at)).unwrap(), b"456");
    assert_eq!(desk.files.read(&path, 20, 3, None).unwrap(), b"");
    assert_eq!(code(desk.files.read(&path, 0, 3, Some(at + 9))), "changed");
    assert_eq!(
        code(desk.files.read(&desk.at("work"), 0, 3, None)),
        "refused"
    );
}

#[test]
fn new_and_renamed_things_never_replace_others() {
    let desk = Desk::new();
    let work = desk.at("work");
    desk.files.create(&work, "a", true).unwrap();
    desk.files.create(&work, "b.txt", false).unwrap();
    assert_eq!(code(desk.files.create(&work, "a", false)), "exists");
    assert_eq!(
        code(desk.files.rename(&desk.at("work/a"), "b.txt")),
        "exists"
    );
    for bad in ["", " ", "..", "x/y", "x\ny"] {
        assert_eq!(
            code(desk.files.create(&work, bad, false)),
            "refused",
            "{bad:?}"
        );
    }
    desk.files.rename(&desk.at("work/b.txt"), "B.txt").unwrap();
    assert_eq!(desk.names("work"), ["B.txt", "a"]);
}

#[test]
fn copies_take_a_free_name_and_moves_replace_nothing() {
    let desk = Desk::new();
    desk.put("work/src/a.txt", "a");
    desk.put("work/a.txt", "other");
    let go = Progress::default();
    let went = desk
        .files
        .copy(
            &[desk.at("work/src"), desk.at("work/a.txt")],
            &desk.at("work"),
            &go,
        )
        .unwrap();
    assert!(
        went[0].ends_with("src 2") && went[1].ends_with("a 2.txt"),
        "{went:?}"
    );
    assert_eq!(desk.read("work/src 2/a.txt"), "a");
    assert_eq!(go.files.load(Ordering::Relaxed), 2);
    let own = desk
        .files
        .copy(&[desk.at("work/src")], &desk.at("work/src"), &go);
    assert_eq!(code(own), "refused");
    let taken = desk
        .files
        .relocate(&[desk.at("work/a.txt")], &desk.at("work/src"), &go);
    assert_eq!(code(taken), "exists");
    desk.files
        .relocate(&[desk.at("work/a 2.txt")], &desk.at("work/src"), &go)
        .unwrap();
    assert_eq!(desk.names("work/src"), ["a 2.txt", "a.txt"]);
}

#[test]
fn a_copy_that_is_stopped_leaves_nothing_behind() {
    let desk = Desk::new();
    desk.put("work/src/a.txt", "a");
    let go = Progress::default();
    go.stop();
    let stopped = desk
        .files
        .copy(&[desk.at("work/src")], &desk.at("work"), &go);
    assert_eq!(code(stopped), "stopped");
    assert_eq!(desk.names("work"), ["src"]);
}

#[test]
fn deleted_things_come_back_from_the_bin() {
    let desk = Desk::new();
    let go = Progress::default();
    desk.put("work/src/a.txt", "a");
    desk.put("work/b.txt", "b");
    let binned = desk
        .files
        .delete(&[desk.at("work/src"), desk.at("work/b.txt")], &go)
        .unwrap();
    assert_eq!((binned.items.len(), binned.problem.is_none()), (2, true));
    assert!(desk.names("work").is_empty());
    assert_eq!(desk.files.binned().len(), 1);
    // The name was taken meanwhile.
    desk.put("work/b.txt", "new");
    let went = desk.files.restore(&binned.id, &go).unwrap();
    assert_eq!(went.len(), 2);
    assert_eq!(desk.names("work"), ["b 2.txt", "b.txt", "src"]);
    assert_eq!(
        (desk.read("work/b.txt"), desk.read("work/b 2.txt")),
        ("new".into(), "b".into())
    );
    assert!(desk.files.binned().is_empty());
    assert_eq!(code(desk.files.restore(&binned.id, &go)), "missing");
}

#[test]
fn an_empty_bin_and_an_old_one_keep_nothing_on_the_disk() {
    let desk = Desk::new();
    let go = Progress::default();
    desk.put("work/a.txt", "a");
    desk.files.delete(&[desk.at("work/a.txt")], &go).unwrap();
    desk.files.empty_bin();
    assert!(
        fs::read_dir(desk.at("rma/data/bin"))
            .unwrap()
            .next()
            .is_none()
    );
    desk.put("work/a.txt", "a");
    let mut binned = desk.files.delete(&[desk.at("work/a.txt")], &go).unwrap();
    binned.at_ms -= KEPT.as_millis() as u64 + 1;
    desk.files.keep(&binned).unwrap();
    assert!(desk.files.binned().is_empty());
    assert!(
        fs::read_dir(desk.at("rma/data/bin"))
            .unwrap()
            .next()
            .is_none()
    );
}

#[test]
fn an_upload_goes_on_where_it_stopped() {
    let desk = Desk::new();
    let path = desk.at("work/a.bin");
    let send = |from, bytes: &[u8]| desk.files.receive(&path, "u1", from, 6, false, bytes);
    assert!(!send(0, b"012").unwrap());
    assert_eq!(desk.files.received(&path, "u1").unwrap(), 3);
    assert!(desk.names("work").is_empty(), "not shown until it is whole");
    assert_eq!(code(send(5, b"5")), "changed");
    assert!(!send(0, b"012").unwrap(), "a part that came twice");
    assert!(send(3, b"345").unwrap());
    assert_eq!(desk.read("work/a.bin"), "012345");
    assert_eq!(code(send(0, b"x")), "exists");
    assert!(desk.files.receive(&path, "u2", 0, 1, true, b"x").unwrap());
    assert_eq!(desk.read("work/a.bin"), "x");
    assert_eq!(code(desk.files.received(&path, "../x")), "refused");
}

#[test]
fn a_search_finds_names_and_lines_but_not_what_stays_closed() {
    let desk = Desk::new();
    desk.put("work/src/tax.ts", "const rate = 1\n  roundTax(rate)\n");
    desk.put("work/node_modules/tax/index.js", "roundtax");
    desk.put("work/.gitignore", "node_modules\n");
    desk.put("work/.rma-bin/tax.ts", "roundTax");
    desk.put("rma/data/tax", "roundTax");
    let gone = Gone::default();
    let names = desk
        .files
        .find_names(desk.dir.path(), "TAX", &gone)
        .unwrap();
    let paths: Vec<_> = names.matches.iter().map(|m| m.path.as_str()).collect();
    assert_eq!(paths, ["work/src/tax.ts", "work/node_modules/tax"]);
    assert!(!names.more);
    let lines = desk
        .files
        .find_text(desk.dir.path(), "roundtax", &gone)
        .unwrap();
    assert_eq!(lines.matches.len(), 1);
    assert_eq!(lines.matches[0].path, "work/src/tax.ts");
    assert_eq!(lines.matches[0].line, Some(2));
    assert_eq!(lines.matches[0].text.as_deref(), Some("roundTax(rate)"));
}

#[test]
fn browsing_starts_somewhere_that_is_there() {
    let desk = Desk::new();
    let places = desk.files.places();
    assert!(places.iter().any(|place| place.kind == "disk"));
    for place in places.iter().filter(|place| place.kind != "disk") {
        assert!(Path::new(&place.path).is_dir(), "{}", place.path);
    }
}
