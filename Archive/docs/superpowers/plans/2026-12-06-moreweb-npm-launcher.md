# `npx moreweb` Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans or superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox syntax for tracking.

**Goal:** Make `npx moreweb` launch the stable OpenRemote desktop app on Windows x64.

**Architecture:** Publish `moreweb` as a separate unscoped package using the existing `npm/bin/openremote.mjs` as its single executable. Stage that source into a small tarball at packaging time so the two commands share download, verification, cache, and launch behavior without introducing a dependency on the older scoped npm release.

**Tech stack:** Node.js >=18.17, npm, GitHub stable release assets, Node's test runner.

**Spec:** The requested command is `npx moreweb`. [The npm channel contract](../../release-channels.md#the-npm-channel) defines the app, platform, asset, and cache behavior to preserve.

## Global constraints

- Keep `@morewebs/openremote` intact, including its `openremote` binary.
- `moreweb@1.0.0` is public, ships no app binaries, and has no runtime dependencies.
- Reuse the portable asset verification and app data/cache identity. No new download path or install hooks.
- The public package README must say Windows x64, explain the first-run download, and link macOS and Linux users to the release page.

## Review focus

- npm must resolve a single executable named `moreweb` from the packed artifact, not just from a source checkout.
- An empty argument list must exercise the same launch path as `openremote`; flags must not be intercepted by a second parser.
- The tarball must not include the app, local files, test fixtures, or a stale second copy of launcher source.
- Publishing must use the correct npm account and the tested tarball, not the scoped package or the application repo.

### Task 1: Package and verify the alias

**Files:** Create `npm/moreweb/package.json`, `npm/moreweb/README.md`, `npm/pack-moreweb.mjs` and `npm/pack-moreweb.test.mjs`. Document the command and publish flow in `docs/release-channels.md` after the tarball check passes.

- [ ] Write a test that runs `node npm/pack-moreweb.mjs <temp-output-directory>` and asserts the tarball is `moreweb-1.0.0.tgz`, npm exposes a single bin named `moreweb`, and an isolated offline `npm exec --yes --package=<absolute-tarball-path> -- moreweb --help` succeeds. Assert there are only the launcher, manifest, README, and license in the tarball. Pin the empty-argument launch path with the existing launcher's default-run test and assert the staged launcher matches the canonical source byte for byte.
- [ ] Run `node --test npm/pack-moreweb.test.mjs` and confirm it fails because the pack command does not exist yet.
- [ ] Implement the pack command. Stage the unscoped manifest, README, repo LICENSE, and the existing launcher in a fresh temporary folder. Give npm a single `moreweb` bin pointing to `bin/openremote.mjs`. Pack with scripts disabled and an explicit destination, then remove only that staging folder. Do not publish from the pack command.
- [ ] Run `node --test npm/pack-moreweb.test.mjs npm/bin/openremote.test.mjs` and confirm both suites pass. Document the offline tarball check and standalone public release command.

### Task 2: Publish the verified tarball

- [ ] Confirm `npm whoami --registry=https://registry.npmjs.org/` reports the intended account. The first check returned 401; sign in interactively and handle npm's second factor without sharing credentials.
- [ ] Recheck the name and the stable release's portable assets, then publish the tested tarball with `npm publish <absolute-tarball-path> --access public --registry=https://registry.npmjs.org/`.
- [ ] From a clean npm cache, check registry metadata and run `npx --yes moreweb@1.0.0 --help`. On Windows x64, verify the no-argument launch separately and report whether a real window was observed.

