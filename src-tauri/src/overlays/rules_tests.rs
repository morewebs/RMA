use super::*;

#[test]
fn mixed_dpi_scales_size_and_inset_but_not_desktop_origin() {
    let work = Bounds {
        x: -1600,
        y: 50,
        width: 1600,
        height: 900,
    };
    let want = (520.0, 170.0);
    let anchor = (Align::Center, Align::End);
    assert_eq!(
        place(work, 1.5, want, anchor, 12.0),
        Some(Bounds {
            x: -1190,
            y: 677,
            width: 780,
            height: 255
        })
    );
}

#[test]
fn tiny_work_area_wins_over_size_and_margin() {
    let work = Bounds {
        x: 25,
        y: -48,
        width: 200,
        height: 90,
    };
    assert_eq!(
        place(work, 2.0, (500.0, 500.0), (Align::Start, Align::End), 12.0),
        Some(work)
    );
    assert_eq!(
        place(
            work,
            f64::NAN,
            (50.0, 20.0),
            (Align::Start, Align::End),
            0.0
        ),
        None
    );
    assert_eq!(
        place(work, 1.0, (0.0, 20.0), (Align::Start, Align::End), 0.0),
        None
    );
}

#[test]
fn only_a_visible_overlay_with_a_hit_region_reads_the_pointer() {
    let region = ClickMode::Region(HitRegion {
        x: 4.0,
        y: 8.0,
        width: 20.0,
        height: 10.0,
    });
    let reads = std::cell::Cell::new(0);
    let read = || {
        reads.set(reads.get() + 1);
        Some((4.0, 8.0))
    };
    assert!(ignore_cursor(false, region, read));
    assert!(ignore_cursor(true, ClickMode::Through, read));
    assert!(!ignore_cursor(true, ClickMode::Interactive, read));
    assert_eq!(reads.get(), 0);
    assert!(!ignore_cursor(true, region, read));
    assert_eq!(reads.get(), 1);
    assert!(ignore_cursor(true, region, || Some((24.0, 8.0))));
    assert!(ignore_cursor(true, region, || None));
}

#[test]
fn a_kind_names_one_window_and_one_page() {
    assert_eq!(overlay_label("voice-bar").as_deref(), Some("ovl-voice-bar"));
    assert_eq!(page_path("voice-bar"), "index.html?window=voice-bar");
    for kind in [
        "",
        "chat",
        "../index",
        "voice?daemon",
        "https://evil.test",
        "*",
        "--foo",
        "x--y",
    ] {
        assert_eq!(overlay_label(kind), None, "{kind}");
    }
}

#[test]
fn an_overlay_stays_on_its_own_console_page() {
    let url = |s: &str| tauri::Url::parse(s).unwrap();
    let dev = url("http://127.0.0.1:5175");
    for good in [
        "tauri://localhost/index.html?window=needs",
        "http://tauri.localhost/index.html?window=needs",
        "https://tauri.localhost/?window=needs",
    ] {
        assert!(own_page(&url(good), "needs", None), "{good}");
    }
    let served = url("http://127.0.0.1:5175/index.html?window=needs");
    assert!(own_page(&served, "needs", Some(&dev)));
    assert!(!own_page(&served, "needs", None));
    for bad in [
        "tauri://localhost/index.html",
        "tauri://localhost/index.html?window=island",
        "tauri://localhost/index.html?window=needs&chatId=1",
        "tauri://localhost/index.html?window=needs#/settings",
        "tauri://localhost/other.html?window=needs",
        "http://tauri.localhost.evil.test/index.html?window=needs",
        "http://tauri.localhost:8080/index.html?window=needs",
        "http://127.0.0.1:9999/index.html?window=needs",
        "https://evil.test/index.html?window=needs",
    ] {
        assert!(!own_page(&url(bad), "needs", Some(&dev)), "{bad}");
    }
}
