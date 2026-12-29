// The app's own commands get an ACL: with a manifest, Tauri checks every
// command against the capabilities, which name the console's webview
// ("main") only. Without one, any page at an app-local address could call
// them - and the built-in browser's tabs are webviews in the same window.
//
// This list is the shell's own commands. A feature's commands are listed in
// its manifest, `features/<id>.json`, and added below (docs/shell-features.md).
const COMMANDS: &[&str] = &[
    "daemon_info",
    "island_chat_files",
    "daemon_restart",
    "reveal_in_folder",
    "tray_prefs",
    "set_tray_prefs",
    "set_working_chats",
    "window_prefs",
    "set_window_prefs",
    "chat_window_open",
    "chat_window_set_pin",
    "chat_window_state",
    "chat_window_update",
    "chat_window_dock",
    "chat_window_show_main",
    "chat_window_forward_action",
    "open_url",
    "android_nightly_update_check",
    "android_nightly_update_install",
    "browser_open",
    "browser_features",
    "browser_tabs",
    "browser_close",
    "browser_set_bounds",
    "browser_show",
    "browser_hide",
    "browser_navigate",
    "browser_back",
    "browser_forward",
    "browser_reload",
    "browser_capture",
    "browser_cdp",
    "browser_stop",
    "browser_zoom",
    "browser_find",
    "browser_print",
    "browser_devtools",
    "browser_viewport",
    "browser_clear_site",
    "browser_open_external",
    "browser_reveal",
    "browser_permission",
    "browser_pick",
    "browser_screencast",
    "browser_save_file",
    "browser_clear_data",
    "browser_share",
    // The phone's own: desktop site, the share sheet, a link's download
    // from its menu (capabilities/mobile.json grants them; no desktop
    // handler exists).
    "browser_desktop_site",
    "browser_share_sheet",
    "browser_download",
    // A small tap the hand feels (a tab swipe, a bookmark kept).
    "browser_haptic",
    // The phone layout's: haptics, the system bars' theme, and what another
    // app shared.
    "phone_haptic",
    "phone_theme",
    "phone_shared",
    "phone_file",
    "phone_lock",
    "phone_set_lock",
    "phone_pressed",
    "phone_notice",
    "phone_clear_notice",
    "phone_work",
    "phone_ask_notices",
    "phone_notice_settings",
    "update_check",
    "update_install",
    "update_open_page",
];

// Every field is read by the crate's tests; the build itself needs the
// commands alone.
#[allow(dead_code)]
#[path = "build_features.rs"]
mod build_features;

/// The shell's commands followed by every feature manifest's, in file order.
/// A bad manifest stops the build with the file and the reason.
fn commands() -> &'static [&'static str] {
    // Cargo watches the whole folder: a manifest added or edited
    // regenerates the permissions.
    println!("cargo:rerun-if-changed=features");
    let manifests = build_features::read(std::path::Path::new("features"), COMMANDS)
        .unwrap_or_else(|err| panic!("shell feature manifest: {err}"));
    let mut all: Vec<&'static str> = COMMANDS.to_vec();
    for manifest in manifests {
        for command in manifest.commands {
            // The app manifest takes a static list; a build script ends
            // when this returns, so leaking the names costs nothing.
            all.push(Box::leak(command.into_boxed_str()));
        }
    }
    Box::leak(all.into_boxed_slice())
}

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("ios") {
        println!("cargo:rerun-if-changed=apple/WebAuthentication.m");
        println!("cargo:rerun-if-changed=apple/SafariPage.m");
        cc::Build::new()
            .file("apple/WebAuthentication.m")
            .file("apple/SafariPage.m")
            .flag("-fobjc-arc")
            .flag("-fblocks")
            .compile("rma_web_authentication");
        println!("cargo:rustc-link-lib=framework=AuthenticationServices");
        println!("cargo:rustc-link-lib=framework=SafariServices");
    }

    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(commands())),
    )
    .expect("failed to run the Tauri build script")
}
