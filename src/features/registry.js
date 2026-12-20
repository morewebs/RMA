// Feature views: one folder per view, src/features/<id>/, holding a
// manifest.js (plain data, checked here) and a View.jsx (the component,
// loaded the first time the view opens). Every list in the console that used
// to name views one by one also reads the registry built here: the routes in
// App.jsx and WebShell.jsx, the sidebar's tiles and groups, the palette's
// glyphs and search rows, the keyboard catalog, Direct mode's hidden tools,
// the views that open over the app, and the DOM smoke walk. A view that lives
// in its own folder never edits those files.
//
// Pure: no React, no DOM, no file system. The bundle hands it the manifests
// from import.meta.glob (manifests.vite.js) and Node reads them from the
// folder (manifests.node.js); package.json "imports" maps #feature-manifests
// to the right one for each. docs/feature-views.md is the contract a feature
// folder follows.

// The console's own views and the sidebar's browser toggle. A feature view
// takes none of these ids: the routes would no longer know which is meant.
export const RESERVED_VIEW_IDS = new Set([
  'workspace-chats',
  'new',
  'board',
  'feed',
  'bots',
  'skills',
  'issues',
  'plugins',
  'automations',
  'machines',
  'settings',
  'account',
  'mobile',
  'metrics',
  'teams',
  'memory',
  'artifacts',
  'browser',
])

// The sidebar tool groups (src/sidebar-tools.js SIDEBAR_TOOL_GROUPS).
export const SIDEBAR_GROUPS = ['Work', 'Setup']

export const MANIFEST_FIELDS = [
  'id',
  'label',
  'icon',
  'terms',
  'group',
  'tile',
  'shortcut',
  'mobileScoped',
  'web',
  'paired',
  'directHidden',
  'popup',
  'smoke',
]

const ID = /^[a-z][a-z0-9]*(?:-[a-z0-9]+)*$/
const MAX_ID = 32
const MAX_LABEL = 32
const MAX_TERM = 40
// A Phosphor component name, as @phosphor-icons/react exports it.
const ICON = /^[A-Z][A-Za-z0-9]*$/
// The combo grammar of src/shortcuts.js (COMBO_RE), kept here so this module
// imports nothing.
const COMBO = /^((Mod|Ctrl|Alt|Shift)\+)*[^+]+$/
const EM_DASH = /\u2014/
const MOBILE_SCOPES = [false, true, 'allow-local']

const isObject = (value) => value !== null && typeof value === 'object' && !Array.isArray(value)
const text = (value, max) =>
  typeof value === 'string' && value.length > 0 && value.length <= max && value.trim() === value && !EM_DASH.test(value)
const exactKeys = (value, keys) => isObject(value) && Object.keys(value).every((key) => keys.includes(key))

// What is wrong with one folder's manifest, one line per problem; an empty
// list means it may join the registry. `entry` is { folder, hasManifest,
// manifest, hasView, error }: `hasManifest` is false when the folder has no
// manifest.js, `hasView` is false when Node found no View.jsx beside it (the
// bundle cannot tell, and leaves it out), and `error` is why the file could
// not be loaded at all.
export function manifestProblems({ folder, manifest, hasManifest, hasView, error } = {}) {
  const where = `src/features/${folder}/manifest.js`
  const say = (line) => `${where}: ${line}`
  if (error) return [say(`could not be loaded (${error})`)]
  if (hasManifest === false) {
    return [say('is missing; a feature folder holds a view (manifest.js and View.jsx), settings (settings.js), or both')]
  }
  if (!isObject(manifest)) return [say('needs a default export that is a plain object')]
  const problems = []
  for (const key of Object.keys(manifest)) {
    if (!MANIFEST_FIELDS.includes(key)) problems.push(say(`\`${key}\` is not a manifest field`))
  }
  for (const key of MANIFEST_FIELDS) {
    if (!Object.hasOwn(manifest, key)) problems.push(say(`\`${key}\` is missing`))
  }
  const m = manifest
  const has = (key) => Object.hasOwn(m, key)

  if (has('id')) {
    if (typeof m.id !== 'string' || !ID.test(m.id) || m.id.length > MAX_ID) {
      problems.push(say(`\`id\` must be lowercase words joined by hyphens, at most ${MAX_ID} characters`))
    } else if (m.id !== folder) {
      problems.push(say(`\`id\` is "${m.id}" but the folder is "${folder}"; they must match`))
    } else if (RESERVED_VIEW_IDS.has(m.id)) {
      problems.push(say(`\`id\` "${m.id}" is one of the console's own views`))
    }
  }
  if (has('label')) {
    if (!text(m.label, MAX_LABEL)) {
      problems.push(say(`\`label\` must be 1 to ${MAX_LABEL} characters with no outer spaces and no em dash`))
    } else if (/harness/i.test(m.label)) {
      problems.push(say('`label` says harness; on screen it is an App'))
    }
  }
  if (has('icon') && (typeof m.icon !== 'string' || !ICON.test(m.icon))) {
    problems.push(say('`icon` must be a Phosphor icon name, such as "Pulse"'))
  }
  if (has('terms') && (!Array.isArray(m.terms) || !m.terms.every((term) => text(term, MAX_TERM)))) {
    problems.push(say(`\`terms\` must be a list of search words, each 1 to ${MAX_TERM} characters`))
  }
  if (has('group') && m.group !== null && !SIDEBAR_GROUPS.includes(m.group)) {
    problems.push(say(`\`group\` must be ${SIDEBAR_GROUPS.map((g) => `"${g}"`).join(' or ')}, or null`))
  }
  for (const key of ['tile', 'web', 'paired', 'directHidden', 'popup']) {
    if (has(key) && typeof m[key] !== 'boolean') problems.push(say(`\`${key}\` must be true or false`))
  }
  if (has('shortcut') && m.shortcut !== null) {
    const keys = m.shortcut?.keys
    if (!exactKeys(m.shortcut, ['keys']) || !Object.hasOwn(m.shortcut, 'keys') ||
      (keys !== null && (typeof keys !== 'string' || !COMBO.test(keys)))) {
      problems.push(say('`shortcut` must be null, or { keys } with a combo such as "Mod+Shift+U" or null'))
    }
  }
  if (has('mobileScoped') && !MOBILE_SCOPES.includes(m.mobileScoped)) {
    problems.push(say('`mobileScoped` must be false, true or "allow-local"'))
  }
  if (has('smoke')) {
    const ways = isObject(m.smoke) ? Object.keys(m.smoke) : []
    const way = ways[0]
    const fine = ways.length === 1 && (
      (way === 'palette' && m.smoke.palette === true) ||
      (way === 'match' && typeof m.smoke.match === 'string' && m.smoke.match.trim().length > 0) ||
      (way === 'skip' && text(m.smoke.skip, 200))
    )
    if (!fine) problems.push(say('`smoke` must be { palette: true }, { match: "<expression>" } or { skip: "<reason>" }'))
  }
  // Fields that only mean something together.
  if (m.paired === true && m.web === false) problems.push(say('`paired` needs `web`: a paired console is a web console'))
  if (m.directHidden === true && m.tile === false) {
    problems.push(say('`directHidden` hides a sidebar tile, so it needs `tile`'))
  }
  if (hasView === false) problems.push(`src/features/${folder}/View.jsx: is missing; the view has nothing to draw`)
  return problems
}

export const isSettingsOnly = (entry) =>
  entry?.hasManifest === false && entry.hasView !== true && entry.hasSettings === true

const freezeFeature = (m) =>
  Object.freeze({
    ...m,
    terms: Object.freeze([...m.terms]),
    shortcut: m.shortcut === null ? null : Object.freeze({ ...m.shortcut }),
    smoke: Object.freeze({ ...m.smoke }),
  })

// The registry: the manifests that pass, in folder order, and every list the
// console derives from them. A folder that fails is left out and its lines
// land in `problems`, so a bad manifest never takes the window down; the
// tests and the build refuse to ship one.
export function buildFeatureRegistry(entries = []) {
  const problems = []
  const features = []
  const keysTaken = new Map()
  // Code-unit order, so the bundle and Node list the views the same way.
  const order = (entry) => String(entry?.folder)
  const sorted = [...entries].sort((a, b) => (order(a) < order(b) ? -1 : order(a) > order(b) ? 1 : 0))
  const ids = new Set()
  for (const entry of sorted) {
    // A folder that only adds settings (settings.js, no manifest.js and no
    // View.jsx) is not a view; src/features/settings-registry.js reads it.
    if (isSettingsOnly(entry)) continue
    const own = manifestProblems(entry)
    const m = entry?.manifest
    if (!own.length && ids.has(m.id)) own.push(`src/features/${entry.folder}/manifest.js: \`id\` "${m.id}" is taken twice`)
    const keys = m?.shortcut?.keys
    if (!own.length && keys && keysTaken.has(keys)) {
      own.push(`src/features/${entry.folder}/manifest.js: \`shortcut\` ${keys} is also ${keysTaken.get(keys)}'s`)
    }
    if (own.length) {
      problems.push(...own)
      continue
    }
    ids.add(m.id)
    if (keys) keysTaken.set(keys, m.id)
    features.push(freezeFeature(m))
  }
  const pick = (test) => Object.freeze(features.filter(test).map((f) => f.id))
  const table = (rows) => Object.freeze(Object.fromEntries(rows))
  return Object.freeze({
    features: Object.freeze(features),
    problems: Object.freeze(problems),
    byId: new Map(features.map((f) => [f.id, f])),
    // Joins STATIC_VIEWS in App.jsx: every feature view is a route.
    ids: pick(() => true),
    // Joins WebShell.jsx STATIC_VIEWS and PAIRED_STATIC.
    webIds: pick((f) => f.web),
    pairedIds: pick((f) => f.paired),
    // Joins POPUP_VIEWS (src/popups.js).
    popupIds: pick((f) => f.popup),
    // Joins DIRECT_HIDDEN_SIDEBAR_TOOLS (src/integration-mode.js).
    directHidden: pick((f) => f.directHidden),
    labels: table(features.map((f) => [f.id, f.label])),
    terms: table(features.map((f) => [f.id, f.terms])),
    // Joins SHORTCUTS (src/sidebar-tools.js): the tiles Settings offers.
    tiles: table(features.filter((f) => f.tile).map((f) => [f.id, f.label])),
    // Joins the items of SIDEBAR_TOOL_GROUPS, group by group.
    groups: table(SIDEBAR_GROUPS.map((group) => [
      group,
      Object.freeze(features.filter((f) => f.group === group).map(({ id, label }) => Object.freeze({ id, label }))),
    ])),
    // Joins ACTIONS (src/shortcuts.js): one navigation action per view with
    // a shortcut, unbound by default when `keys` is null.
    actions: Object.freeze(features.filter((f) => f.shortcut).map((f) => Object.freeze({
      id: `view-${f.id}`,
      group: 'navigation',
      label: f.label,
      keys: f.shortcut.keys,
      navigates: true,
    }))),
    // What scripts/smoke.mjs walks: how to open each view and where it lands.
    smoke: Object.freeze(features.map((f) => Object.freeze({
      name: f.id,
      label: f.label,
      hash: `#${f.id}`,
      popup: f.popup,
      ...f.smoke,
    }))),
  })
}
