Test-only built-in plugin. `src/features/built-in-wiring.test.js` points the
Node loader here (`RMA_FEATURES_DIR`) to prove that turning a built-in plugin
off takes its view, tile, key, Settings tab and search rows with it, and that
turning it on brings them back. Vite never reads this folder, so nothing here
reaches a build.
