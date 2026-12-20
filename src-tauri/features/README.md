One JSON manifest per shell feature: `<id>.json`, shaped
`{ "commands": ["<command>", ...], "platform": "desktop" | "mobile" | "all" }`.
`build.rs` declares the commands so Tauri generates their permissions, and
`node scripts/check-tab-acl.mjs` checks each is granted once, by
`capabilities/feature-<id>.json`, to the console's `main` webview and
registered in the "feature commands" handler block. The contract is
`docs/shell-features.md`.
