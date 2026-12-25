//! Shell feature blocks (docs/shell-features.md). Each feature's Tauri
//! commands live in `features/<module>.rs` here, are listed in the manifest
//! `src-tauri/features/<id>.json`, are granted by
//! `src-tauri/capabilities/feature-<id>.json`, and are registered in the
//! "feature commands" block of `generate_handler!` (`desktop.rs` for desktop
//! features, the Android handler in `mobile.rs` for phone ones).
//!
//! A feature adds one line here, gated to where its commands run:
//! `#[cfg(desktop)] pub mod <module>;` for a desktop feature,
//! `#[cfg(target_os = "android")] pub mod <module>;` for a phone one, and no
//! gate for one on every platform. The module name is the id with `-` as `_`.

#[cfg(desktop)]
pub mod focus;
#[cfg(desktop)]
pub mod global_keys;
#[cfg(desktop)]
pub mod island;
#[cfg(desktop)]
pub mod island_settings;
#[cfg(desktop)]
pub mod system_notify;
