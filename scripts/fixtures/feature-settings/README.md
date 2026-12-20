Test-only feature settings. `src/features/settings-wiring.test.js` points the
Node loader here (`RMA_FEATURES_DIR`) to prove that Settings and both searches
pick up a feature's tabs, and `src/settings-search-targets.test.js` runs its
guard over these folders. `sample` adds settings only; `sample-group` is also
a view and adds a group of its own. Vite never reads this folder, so nothing
here reaches a build.
