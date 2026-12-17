# Feature views

A feature view is a console page that lives in its own folder and is listed by
a registry, so adding one edits none of the shared files (`App.jsx`,
`WebShell.jsx`, the sidebar, the palette, the keyboard catalog, the smoke walk).
The console's own views stay where they are; the registry adds to their lists.

## The folder

```
src/features/<id>/
  manifest.js   plain data, the default export (checked by src/features/registry.js)
  View.jsx      the component, default export, loaded the first time the view opens
```

Anything else the feature needs (pure logic with its `.test.js`, a CSS file
with its own class prefix, small components) may sit in the same folder. A
folder under `src/features/` is a feature view when it holds either file, and
then it must hold both. A folder may instead (or also) add Settings tabs with a
`settings.js` and `Settings.jsx` ([feature-settings.md](feature-settings.md));
one with settings only is not a view.

## manifest.js

Every field is required, and an unknown field is refused, so a typo never
quietly does nothing.

```js
export default {
  id: 'pulse',              // the folder's name: lowercase words joined by hyphens, at most 32 characters
  label: 'Pulse',           // what the sidebar, palette, pane header and search call it (1 to 32 characters)
  icon: 'Pulse',            // a Phosphor icon name, as @phosphor-icons/react exports it
  terms: ['status'],        // extra search words for the palette ([] for none)
  group: 'Work',            // the sidebar tool group it joins in search: 'Work', 'Setup' or null
  tile: true,               // offered as a sidebar tile in Settings (never switched on by itself)
  shortcut: { keys: null }, // null: no keyboard action; { keys: null }: an action with no default key;
                            // { keys: 'Mod+Alt+Shift+U' }: that default (it may not repeat another default)
  mobileScoped: true,       // on a phone: false draws it as is, true picks a Machine first,
                            // 'allow-local' picks a Machine or the phone itself
  web: true,                // the web console (/app/) routes and lists it
  paired: false,            // a paired web console shows it too (needs web)
  directHidden: false,      // Direct mode hides its sidebar tile (needs tile)
  popup: false,             // opens in the window over the app instead of in a pane
  smoke: { palette: true }, // how scripts/smoke.mjs reaches it: { palette: true } finds its row under
                            // Views in Ctrl+K; { match: "<expression over a sidebar button x>" } presses
                            // a sidebar control; { skip: '<reason>' } records why it cannot be walked
}
```

The id may not be one of the console's own views (`RESERVED_VIEW_IDS` in
`registry.js`), and the label follows the copy rules: no em dash, App rather
than harness.

## View.jsx

```jsx
export default function View({ web, paired, popup, searchTarget, onOpenView, onOpenChat, onStartChat, onClose }) {
  ...
}
```

- `web`, `paired`: which console draws it. Desktop and phones get `false` for both.
- `popup`: drawn in the window over the app; `onClose()` closes it. In a pane, `onClose` is null.
- `searchTarget`: `{ view, record }` when the palette opened one of the view's records, else null.
- `onOpenView(id)`, `onOpenChat(id)`, `onStartChat(prompt, { harnessId, model, botId, botName })`.

Data comes from `useConsole()` as in any view. A view in a pane already sits
inside the pane's `ViewBoundary`; a popup view gets a `ComponentBoundary`.
RMA's design contract applies in full: tokens from `src/base.css`, `PickerMenu`
for every dropdown, `Toggle` for switches, `dv-modal` for dialogs, both
reduced-motion switches, `errorCopy` for errors. The guard tests that sweep the
console's views also read `src/features/` (`src/console-sources.js`).

## What reads the registry

| List | Where |
|---|---|
| Routes (`STATIC_VIEWS`) and the pane's view | `src/App.jsx`, `src/web/WebShell.jsx` (`web`, `paired`) |
| Views over the app | `src/popups.js` `POPUP_VIEWS`, `WEB_POPUPS` in `WebShell.jsx` |
| Sidebar tiles and groups | `src/sidebar-tools.js` `SHORTCUTS`, `SIDEBAR_TOOL_GROUPS`, `shortcutShown` |
| Sidebar glyphs and palette glyphs | `FEATURE_ICONS` in `src/features/index.jsx` |
| Search labels and terms | `src/app-search.js` |
| Keyboard catalog and its wire | `src/shortcuts.js` `ACTIONS`, `FeatureShortcuts` in both shells, `PLUGIN_KEY_ACTIONS` |
| Direct mode | `src/integration-mode.js` `DIRECT_HIDDEN_SIDEBAR_TOOLS` |
| DOM smoke walk | `scripts/smoke.mjs` (`FEATURES.smoke`) |

## How the manifests are found

- In the bundle, `src/features/manifests.vite.js` collects them with
  `import.meta.glob` (eager); `src/features/index.jsx` loads each `View.jsx`
  with a lazy glob.
- In Node (tests, `scripts/smoke.mjs`, the Vite plugin),
  `src/features/manifests.node.js` lists the folder.
- `package.json` `"imports"` serves one or the other as `#feature-manifests`, so
  `src/features/views.js` (the built registry) works in both.
- `vite.features.js` turns the manifests' icon names into named Phosphor imports
  (`virtual:feature-icons`), stops a build while any manifest fails its checks,
  and reloads the dev page when a manifest changes.

A manifest that fails is left out of the running console with a console line,
never taking the window down; `src/features/features.test.js` and the build
refuse to ship it. `scripts/fixtures/feature-views/` holds test-only views that
`src/features/features-wiring.test.js` runs through every list above.
