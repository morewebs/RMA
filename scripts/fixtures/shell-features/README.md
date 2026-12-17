Test-only shell feature blocks. `node scripts/check-tab-acl.mjs --self-test`
copies these manifests and capabilities into a scratch copy of the tree, adds
their commands to the "feature commands" handler blocks, and proves the check
passes them and fails each broken variant. `src-tauri/src/build_features_tests.rs`
reads the same manifests with the parser `build.rs` uses. Nothing here reaches
a build: the shell reads `src-tauri/features/` only.
