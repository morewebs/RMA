Test-only feature views. `src/features/features-wiring.test.js` points the
Node manifest loader here (`RMA_FEATURES_DIR`) to prove that every console
list picks up a feature folder. Vite never reads this folder, so nothing here
reaches a build.
