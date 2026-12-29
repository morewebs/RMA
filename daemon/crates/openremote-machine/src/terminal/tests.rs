use super::backlog::Backlog;
use super::order::Order;
use super::scan::Scan;

#[test]
fn a_title_and_a_folder_are_read_however_the_bytes_are_cut() {
    let mut scan = Scan::default();
    for part in [
        "\x1b",
        "]0;vi",
        "m tax.ts\x07text\x1b]7;file://h/srv",
        "\x1b\\",
    ] {
        scan.read(part.as_bytes());
    }
    assert_eq!(scan.title.as_deref(), Some("vim tax.ts"));
    assert_eq!(scan.folder.as_deref(), Some("file://h/srv"));
    assert!(scan.is_whole());
}

#[test]
fn a_picture_in_an_escape_is_passed_over() {
    let mut scan = Scan::default();
    scan.read(b"\x1bPq#0;2;0;0;0\x07]0;not a title\x07");
    assert!(!scan.is_whole());
    scan.read(b"\x1b\\\x1b]2;after\x07");
    assert_eq!(scan.title.as_deref(), Some("after"));
}

#[test]
fn modes_are_put_back_with_the_other_screen_first() {
    let mut scan = Scan::default();
    scan.read(b"\x1b[?25l\x1b[?2004;1h\x1b[?1049h\x1b[?2026h\x1b=\x1b[31m");
    assert_eq!(
        String::from_utf8(scan.modes()).unwrap(),
        "\x1b[?1049h\x1b[?1h\x1b[?25l\x1b[?2004h\x1b="
    );
    scan.read(b"\x1bc");
    assert!(scan.modes().is_empty());
}

#[test]
fn a_reader_gets_what_came_after_the_place_it_knows() {
    let mut log = Backlog::default();
    log.push(b"one\ntwo\n");
    let first = log.read(None, 100);
    assert!(first.afresh);
    assert_eq!(
        (first.next, first.bytes.as_slice()),
        (8, &b"one\ntwo\n"[..])
    );
    log.push(b"three");
    let more = log.read(Some(8), 3);
    assert!(!more.afresh);
    assert_eq!((more.next, more.bytes.as_slice()), (11, &b"thr"[..]));
    // A place from before RMA restarted.
    assert!(log.read(Some(9_999), 100).afresh);
}

#[test]
fn a_long_history_begins_with_a_whole_line_and_its_modes() {
    let mut log = Backlog::default();
    log.push(b"\x1b[?1049h");
    let line = "a line with an \u{e9} and \x1b[32mcolour\x1b[0m\r\n";
    for _ in 0..60_000 {
        log.push(line.as_bytes());
    }
    let read = log.read(Some(0), usize::MAX);
    assert!(read.afresh && read.from > 0);
    let text = String::from_utf8(read.bytes).unwrap();
    assert!(text.starts_with(&format!("\x1b[?1049h{line}")));
    assert!(text.len() <= 1024 * 1024 + 16);
    assert_eq!(read.next, log.end());
}

#[test]
fn keys_are_typed_in_order_and_once() {
    let mut order = Order::default();
    let part = |text: &str| text.as_bytes().to_vec();
    assert_eq!(order.take("desk", 0, part("l")), [part("l")]);
    assert!(order.take("desk", 2, part("\r")).is_empty());
    // Another device types meanwhile.
    assert_eq!(order.take("phone", 7, part("x")), [part("x")]);
    assert_eq!(order.take("desk", 1, part("s")), [part("s"), part("\r")]);
    // Its answer was lost, so it came again.
    assert!(order.take("desk", 1, part("s")).is_empty());
    assert_eq!(order.next("desk"), 3);
    assert_eq!(order.next("nobody"), 0);
}

#[test]
fn a_part_that_is_late_is_taken_however_much_waits_for_it() {
    let mut order = Order::default();
    order.take("desk", 0, vec![0]);
    for number in 2..200 {
        assert!(order.take("desk", number, vec![1]).is_empty());
    }
    assert!(order.take("desk", 1, vec![2]).len() > 1);
}

mod live {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::super::{Size, Terminal, TerminalError, Terminals};

    const SIZE: Size = Size { cols: 90, rows: 24 };
    const LONG: Duration = Duration::from_secs(60);

    async fn open(all: &Terminals, folder: &std::path::Path) -> Arc<Terminal> {
        let (all, folder) = (all.clone(), folder.to_str().unwrap().to_owned());
        tokio::task::spawn_blocking(move || all.open(&folder, None, SIZE).unwrap())
            .await
            .unwrap()
    }

    /// Reads on until `seen` is in it.
    async fn until(terminal: &Terminal, seen: &str) -> String {
        let end = Instant::now() + LONG;
        let mut from = None;
        let mut all = Vec::new();
        loop {
            let read = terminal.read(from, 64 * 1024);
            all.extend(read.bytes);
            from = Some(read.next);
            let text = String::from_utf8_lossy(&all).into_owned();
            if text.contains(seen) {
                return text;
            }
            assert!(Instant::now() < end, "never saw {seen:?} in {text:?}");
            terminal.news(from, None, Duration::from_secs(1)).await;
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_shell_works_for_whoever_comes_and_ends() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("here-it-is.txt"), "").unwrap();
        let all = Terminals::default();
        let terminal = open(&all, dir.path()).await;
        // The words typed are echoed, so what is looked for is not among them.
        terminal.write("desk", 0, b"ls\r".to_vec()).unwrap();
        until(&terminal, "here-it-is.txt").await;

        terminal.resize(Size { cols: 0, rows: 40 });
        let view = all.list().remove(0);
        assert_eq!((view.size.cols, view.size.rows), (2, 40));
        assert_eq!(view.ended, None);
        terminal.resize(SIZE);

        // Somebody else, later, from the start.
        until(&terminal, "here-it-is.txt").await;

        terminal.write("phone", 4, b"exit 7\r".to_vec()).unwrap();
        let end = Instant::now() + LONG;
        while terminal.view().ended.is_none() {
            assert!(Instant::now() < end, "it never ended");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(terminal.view().ended, Some(7));
        assert!(matches!(
            terminal.write("desk", 1, b"ls\r".to_vec()),
            Err(TerminalError::Gone)
        ));
        assert!(!terminal.read(None, 1024).bytes.is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn closing_ends_what_runs_in_it() {
        let dir = tempfile::tempdir().unwrap();
        let all = Terminals::default();
        let terminal = open(&all, dir.path()).await;
        let id = terminal.id().to_owned();
        let waits = Arc::clone(&terminal);
        let told = tokio::spawn(async move { waits.news(None, Some(99), LONG).await });
        let closes = all.clone();
        tokio::task::spawn_blocking(move || closes.close(&id).map(drop).unwrap())
            .await
            .unwrap();
        told.await.unwrap();
        assert!(terminal.view().ended.is_some());
        assert!(all.list().is_empty());
        assert!(matches!(all.get(terminal.id()), Err(TerminalError::Gone)));
    }

    #[test]
    fn a_folder_that_is_not_there_is_said() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("gone");
        let opened = Terminals::default().open(gone.to_str().unwrap(), None, SIZE);
        assert!(matches!(opened, Err(TerminalError::NoFolder(_))));
        let opened = Terminals::default().open("~", Some("no such shell"), SIZE);
        assert!(matches!(opened, Err(TerminalError::NoShell)));
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_program_in_front_is_seen() {
        let dir = tempfile::tempdir().unwrap();
        let all = Terminals::default();
        let terminal = open(&all, dir.path()).await;
        terminal
            .write("desk", 0, b"echo re''ady; sleep 300\r".to_vec())
            .unwrap();
        until(&terminal, "ready").await;
        let end = Instant::now() + LONG;
        while terminal.view().busy != Some(true) {
            assert!(Instant::now() < end, "sleep was never seen");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        all.close_all();
    }
}
