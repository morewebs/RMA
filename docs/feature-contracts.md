# Feature contracts

What a feature author uses, and nothing else. Each part links to its full page.
Use one id for a feature everywhere: `src/features/<id>/`, the daemon module,
the shell manifest.

Rules that apply to all of it: copy goes through `t()`; no em dash, App rather
than harness; anything that makes noise or notifies has an off switch; nothing
leaves the computer until the person turns it on; dark theme, tokens from
`src/base.css`, `PickerMenu` for dropdowns, `Toggle` for switches, both
reduced-motion switches, and late content never moves what is already shown.

## Views ([feature-views.md](feature-views.md))

- `src/features/<id>/manifest.js` (default export, every field required: `id`,
  `label`, `icon`, `terms`, `group`, `tile`, `shortcut`, `mobileScoped`, `web`,
  `paired`, `directHidden`, `popup`, `smoke`) and `View.jsx` (default export).
- View props: `web`, `paired`, `popup`, `searchTarget`, `onOpenView`,
  `onOpenChat`, `onStartChat`, `onClose`. Data comes from `useConsole()`.

## Built-in plugin ([plugins/built-in.md](plugins/built-in.md))

- `plugin.js` makes the feature a plugin the person turns on and off under
  Installed. `Plugin.jsx` holds what runs while it is on (`Background`), what
  off would end (`ending`) and how to end it (`off`).

## Settings ([feature-settings.md](feature-settings.md))

- `settings.js` exports `sections`, `rows`, `blurbs`, and optionally `groups`
  and `terms`. Rows are `row(key, section, label, detail, terms)` from
  `../settings-registry.js`; `key` starts with `<section>-`. A sixth argument,
  `'desktop'`, marks a row its page draws only in the desktop app.
- `Settings.jsx` default-exports `{ [sectionId]: Component }`. Every row has a
  `data-stg="<key>"` in a `.jsx` file of the folder.
- A row exists only where its tab is listed: give settings that do nothing on a
  phone or the web their own tab with `phone: false` or `web: false`.
- Mark copy with `N_()` in `settings.js` and draw it with `t()`. The rail and
  the settings search still show these labels in English.

## Daemon ([features-hub.md](features-hub.md))

- `daemon/crates/openremote-daemon/src/features/<id>.rs` (or a folder) with a
  `REGISTRATION: Registration { id, mount, openapi }`, plus `mod <id>;` and one
  `REGISTRY` line in `features/mod.rs`.
- `mount(FeatureContext) -> Mounted`: `.routes(router)`, `.app_routes(router)`,
  `.background(name, || async {})`. The context gives a private folder, atomic
  owner-only writes, encrypted `secrets()` and `notify_data_changed`.
- Routes are console-only. Another device reaches one only through a
  `PEER_ROUTES` row and [cloud-trust-model.md](cloud-trust-model.md).

## Shell ([shell-features.md](shell-features.md))

- Commands in `src-tauri/src/features/<module>.rs`, declared in
  `src-tauri/features/<id>.json` (`{ commands, platform }`), granted by
  `src-tauri/capabilities/feature-<id>.json` (`webviews: ["main"]`), and listed
  in the "feature commands" block of `generate_handler!`.
- In JavaScript, guard with `hasTauri` and invoke lazily.

## Overlays

- Shell: `Overlay::create(app, kind)` (from a worker or async command), then
  `show(Placement { monitor, size, anchor, inset }, ClickMode)` and `hide()`.
  `ClickMode` is `Through`, `Interactive` or `Region(HitRegion)`.
- Page: `src/features/<id>/overlays/<kind>.jsx`, default export. `chat` is
  taken. The page may listen for events; anything more needs
  `capabilities/overlay-<kind>.json`.
- An overlay is its own JavaScript context with no card stack and no news of
  chats. `notify()` belongs to the main window: an island or strip registers a
  channel there and forwards to its window with a Tauri event. `playCue` and
  `t()` work in an overlay.

## Global shortcuts

- Add a row to `ACTIONS` in `src/shortcuts.js` with `scope: 'global'` and
  `keys: null`. Manifest shortcuts are in-app only.
- `src/global-keys.js`, main window only: `onGlobalKey(fn)` (resolves to the
  disposer), `globalKeysHandlers(ids, overrides, mac)` whenever the handled ids
  or overrides change, `globalKeysSave(id, keys, enabled)`, `globalKeysReport`,
  `globalKeysReset`, `globalKeysSuspend(on)`. In a browser or on a phone these
  do nothing.
- No action is registered yet, and Settings has no row that records a global
  key. The first feature with one brings both.

## Copy ([i18n.md](i18n.md))

`t('Text with {name}', { name })`, `tn(one, other, count)`, `N_('Text')` for
tables, `formatDate` / `formatNumber` / `formatList`. Import from
`src/i18n/index.js`. English is the only language that ships today, and the
shell and phone halves (`src/i18n/native.js`) answer `unavailable`.

## Sounds ([sounds.md](sounds.md))

- `playCue(name)`, `fadeOutCue(name, seconds)`, `toggleSounds()`, `soundStore`
  from `src/features/sounds/sounds.js`. Names are in `cues.js`.
- A cue that goes with a notification is played by `notify()`, not by you.
- Set `listed` on a cue in `cues.js` in the change that starts playing it: that
  is its switch in Settings, and a test names the cues that have one.
- The person may put a file of their own in place of any listed cue.

## Notifications ([notifications.md](notifications.md))

```js
import { notify, settle } from '../notify/notify.js'
notify('service', { key: 'ci:123', title, body, tone: 'failure' })
```

- Kind ids, exactly: `approval`, `question`, `finished`, `failed`, `limited`,
  `bot_done`, `service`, `update`, `whats-new`, `focus`, `recap`. Anything else
  is dropped with a console warning. A new one is a row in `kinds.js`, and a
  kind you start sending gets `listed: true` there.
- Words go in `title` and `body` (or `line`). No other field is shown.
- Chat approvals, questions, finishes and failures are already sent by
  `NotifyWatcher`. Do not send them again; hear them with `onNotify`.
- Surfaces: `registerChannel('os' | 'island' | 'push', { deliver, retract })`.
  Rules: `registerLooking(fn)`, `registerHold(fn)` (pause). A producer that had
  to ask first passes `looking: true`.
- An error or a note that is no notification goes straight to the stack:
  `toastStore.push({ title, body, tone: 'red' })` from `src/toasts.js`. The
  notification switches leave it alone.
- `os` is the system's own notification, from the desktop's main window. No
  `island` or `push` channel exists yet.

## Not built

The helper turn (one tool-less request on a chosen App or Model endpoint) has
no route and no client. Do not show a control that needs it as working.
