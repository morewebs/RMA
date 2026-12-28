# Feature settings

Settings fills the app. Each group is one tab in the rail and one page.
A page may hold several sections when a person looks for them together, such as
Startup and Window; each keeps its own title and its own id, so a link to it
still works. A subject of its own gets a group of its own. The pages that hold
several are listed in `src/settings-search.test.js`.
A feature folder adds its tabs without editing the shared files (`src/settings-search.js`,
`src/SettingsView.jsx`, `src/settings-search-targets.test.js`). The console's
own tabs, one file each in `src/settings-pages/`, stay where they are; the
registry adds to their lists.

## The folder

```
src/features/<id>/
  settings.js    plain data, named exports (checked by src/features/settings-registry.js)
  Settings.jsx   one component per tab, as a default export keyed by section id
```

A folder may hold settings only (no `manifest.js`, no `View.jsx`), a view only
(see [feature-views.md](feature-views.md)), or both. Anything else the
feature needs (pure logic with its `.test.js`, a CSS file with its own class
prefix, small components) may sit in the same folder.

## settings.js

The shapes are the ones `src/settings-search.js` already uses. `sections`,
`rows` and `blurbs` are required; `groups` and `terms` are optional. Any other
export is refused, so a typo never quietly does nothing.

```js
import { row } from '../settings-registry.js'

// Optional: a new group in the rail. It sits before Browser, in folder order.
export const groups = [
  { id: 'pulse', label: 'Pulse', detail: 'Cues and quiet hours', phoneDetail: 'Cues', icon: 'Bell' },
]

// The tabs. They follow the group's own tabs, in folder order, then in the
// order listed here.
export const sections = [
  { id: 'pulse', label: 'Cues', group: 'preferences', phone: true, machine: true },
  { id: 'pulse-quiet', label: 'Quiet hours', group: 'pulse', phone: false, web: false },
]

// What the settings search (and the app-wide search) finds inside the tabs.
export const rows = [
  row('pulse-volume', 'pulse', 'Cue volume', 'How loud a cue plays.', ['loudness', 'audio']),
]

// One line per tab: shown under its heading and as its own search result.
// Every tab needs one, so do not repeat it in the body.
export const blurbs = {
  pulse: 'What RMA plays when a chat needs you.',
  'pulse-quiet': 'When no cue plays.',
}

// Optional: words that find a tab by what lives inside it.
export const terms = {
  pulse: ['sound', 'chime'],
}
```

| Field | Rule |
|---|---|
| group `id` | the folder's name, or starts with `<folder>-`; not a group Settings or another feature has |
| group `label`, `detail`, `phoneDetail` | 1 to 32 characters for the label, 1 to 80 for the details; `phoneDetail` is optional |
| group `icon` | a Phosphor icon name, as `@phosphor-icons/react` exports it; joins `CATEGORY_ICONS` |
| section `id` | the folder's name, or starts with `<folder>-`; never one of Settings' own ids, never starting like a row Settings builds from data (`harness`, `mcp`, `archived`, `plugin`, `models`, `endpoint`, `keyboard`) |
| section `label` | 1 to 32 characters |
| section `group` | a Settings group (`account`, `preferences`, `sidebar`, `startup`, `notifications`, `island`, `focus`, `keyboard`, `projects`, `integrations`, `agents`, `models`, `mcp-servers`, `plugins`, `browser`, `machine-mcp`, `connected-apps`, `support`) or one a feature adds |
| section `phone` | `true` to show it on a phone |
| section `web` | optional, default `true`; `false` keeps it off the web console |
| section `machine` | optional, default `false`; `true` for settings a Machine keeps: the Machine picker (the web console's `machineControl`) is drawn once a page, under the header of its first such tab |
| section `last` | optional, default `false`; `true` puts the tab at the end of its group, after the tabs of later folders |
| row | `row(key, section, label, detail, terms, only)`: `section` is one of this feature's tabs, `key` starts with `<section>-`, label 1 to 80 characters, detail 1 to 300, terms 1 to 40 characters each; `only` is optional, and `'desktop'` keeps a row its tab draws only in the desktop app out of every other search |

A group must hold at least one tab. No label, detail or blurb has an em dash,
and on screen it is an App, never a harness. An id taken twice is refused:
between two features, the first folder in name order keeps it and the second
is left out whole.

When a page or a row goes, say where its old links lead in `RETIRED_SECTIONS`
or `RETIRED_KEYS` (`src/settings-search.js`), and keep its old name among the
search terms. A setting that lives on another screen, such as the weekly
history in Metrics, is listed in `VIEW_ROWS` there.

A row only exists where it is drawn. Put a row that only some consoles can
show in a tab that only those consoles list (`phone`, `web`), or mark it
`'desktop'`, so the search never offers a result that lands nowhere.

## Settings.jsx

```jsx
function Cues({ web }) {
  return (
    <div className="pn-list pn-list--tight">
      <div className="pn-row" data-stg="pulse-volume">
        <div><div className="pn-name">Cue volume</div><div className="pn-detail">How loud a cue plays.</div></div>
        ...
      </div>
    </div>
  )
}

function QuietHours() { ... }

export default {
  pulse: Cues,
  'pulse-quiet': QuietHours,
}
```

- Every tab in `settings.js` needs a component here, keyed by its id.
- Every row needs a `data-stg="<key>"` on the element it describes, in one of
  the folder's own `.jsx` files: the search lands on it, highlights it and
  moves focus to its first control.
- `Page` (`src/settings-pages/Page.jsx`) draws the wrapper: `<section className="stg-section"
  data-stg="<id>">`, the `stg-head` header with the tab's label, and the
  Machine picker on the page's first tab that says `machine`. The component draws only the
  body, below the header. `web` says the web console draws it.
- Each tab sits inside a `ComponentBoundary`, so a failing tab never takes
  Settings down.
- `Settings.jsx` is read eagerly, so a search result's row is on the page the
  moment its tab shows.

- A `pn-list` is one card and its rows. Keep the options people change often in
  the card and put the rare ones in a `SettingsFold` (`src/settings-controls.jsx`);
  a search result opens the fold it is in. `SettingsGroup` puts a short heading
  over a card, and `Segmented` is for two to four short choices.

RMA's design contract applies in full: `pn-list` and `pn-row`, tokens from
`src/base.css`, `PickerMenu` for every dropdown, `Toggle` for switches,
`dv-modal` for dialogs, both reduced-motion switches, `errorCopy` for errors.
Console-only preferences go through `src/settings.js`; settings a Machine keeps
go to the daemon (see the implementer's notes on where a preference is stored).

## What reads the registry

| List | Where |
|---|---|
| Groups (`SETTING_GROUPS`), tabs (`SECTIONS`), the index (`SETTINGS_ENTRIES`), blurbs and terms | `src/settings-search.js` (`FEATURE_SETTINGS`) |
| Phone and web filters | `visibleSections` in `src/settings-search.js` |
| Rail glyphs | `CATEGORY_ICONS` in `src/settings-icons.js`, from `FEATURE_CATEGORY_ICONS` |
| Tab wrappers and bodies | `src/settings-pages/Page.jsx`, `src/SettingsView.jsx`, `FeatureSettingsSection` in `src/features/settings-sections.jsx` |
| App-wide search | `searchSettingRows` in `src/app-search.js` (through `SETTINGS_ENTRIES`) |
| Search targets guard | `src/settings-search-targets.test.js` |

## How the files are found

- In the bundle, `src/features/manifests.vite.js` collects every `settings.js`
  with `import.meta.glob` (eager); `src/features/settings-sections.jsx` reads
  every `Settings.jsx` the same way.
- In Node (tests, the Vite plugin), `src/features/manifests.node.js` lists the
  folder.
- `vite.features.js` adds each new group's glyph to `virtual:feature-icons`,
  stops a build while any `settings.js` fails its checks (against Settings' own
  ids too, `OWN_SETTINGS`), and reloads the dev page when one changes.

A `settings.js` that fails is left out of the running console with a console
line, never taking Settings down; `src/features/settings-wiring.test.js` and
the build refuse to ship it. `scripts/fixtures/feature-settings/` holds
test-only folders that the wiring and targets tests run through every list
above.
