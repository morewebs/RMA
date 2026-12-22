// Settings sections and the index behind the settings search. Pure - no
// React, no DOM - so the ranking is tested directly under node:test.
//
// One entry per settings row: the label and detail read as the row reads,
// and `terms` carry the words a person might search for instead (theme,
// shortcut, port). A new row in SettingsView belongs here too, or the
// search cannot find it. Rows whose list is daemon data (harnesses, MCP
// servers, archived chats, model endpoints) are not written down here at
// all: `dynamicEntries` builds them from the same arrays the view draws, so
// a seventh harness or a new archived chat is searchable without an edit.
//
// A feature folder may add tabs of its own (src/features/<id>/settings.js,
// docs/feature-settings.md): its groups, sections, rows, blurbs and terms join
// the lists below, checked by src/features/settings-registry.js.

import { CATALOG, GROUPS, fuzzyScore } from './shortcuts.js'
import { N_, t } from './i18n/index.js'
import { harnessName } from './harness-names.js'
import { chatTitle, text } from './shape.js'
import { pluginSlug } from './plugin-runtime.js'
import { FEATURE_ENTRIES } from '#feature-manifests'
import { buildSettingsRegistry, placeGroups, placeSections, row } from './features/settings-registry.js'

// Category order and section order are shared by the rail, the compact
// directory, and search. Section ids are stable even when labels change.
// SETTING_GROUPS and SECTIONS, below, add the feature folders' own.
const OWN_GROUPS = [
  { id: 'chats', label: 'Chats', detail: 'New chat defaults, project folders and archive', previousLabel: 'Chats & projects' },
  { id: 'preferences', label: 'Preferences', detail: 'Display, window and shortcuts', phoneDetail: 'Display, startup and shortcuts', previousLabel: 'App preferences' },
  { id: 'integrations', label: 'Coding Apps', detail: 'Models, agent delegation, MCP and plugins', previousLabel: 'Apps & integrations' },
  { id: 'account', label: 'Cloud account', detail: 'Sign-in, device sync and privacy', previousLabel: 'Account & devices' },
  { id: 'browser', label: 'Browser', detail: 'Search, site access and data' },
  { id: 'support', label: 'About RMA', detail: 'Version, updates and diagnostics', previousLabel: 'About & support' },
]

const OWN_SECTIONS = [
  { id: 'new-tasks', label: 'New chat defaults', group: 'chats', phone: true },
  { id: 'confirmations', label: 'Projects', group: 'chats', phone: true },
  { id: 'archived', label: 'Archived chats', group: 'chats', phone: true },
  { id: 'appearance', label: 'Appearance', group: 'preferences', phone: true },
  { id: 'startup', label: 'Window & startup', group: 'preferences', phone: true },
  { id: 'keyboard', label: 'Keyboard shortcuts', group: 'preferences', phone: true },
  { id: 'harnesses', label: 'Apps', group: 'integrations', phone: true },
  { id: 'integration-mode', label: 'Integration mode', group: 'integrations', phone: true },
  { id: 'models', label: 'Model endpoints', group: 'integrations', phone: true },
  { id: 'agents', label: 'Agent delegation', group: 'integrations', phone: true },
  { id: 'mcp-servers', label: 'MCP servers', group: 'integrations', phone: true },
  { id: 'plugins', label: 'Plugin settings', group: 'integrations', phone: true },
  { id: 'cloud', label: 'Cloud account', group: 'account', phone: true },
  { id: 'browser', label: 'Browser', group: 'browser', phone: false },
  { id: 'this-install', label: 'Version & updates', group: 'support', phone: true },
  { id: 'diagnostics', label: 'Diagnostics', group: 'support', phone: true },
]

// A section's own search result: the tab itself is a destination, even
// before any of its rows have data to show.
const BLURBS = {
  'new-tasks': 'Choose the app, model, effort and permissions for new chats.',
  appearance: 'How the console looks and moves.',
  startup: 'Controls what opens and what happens when you close the window.',
  keyboard: 'Keys for every action.',
  cloud: 'Your account and this device.',
  'integration-mode': 'Choose between Direct, Standard, and Ultra RMA integration levels.',
  harnesses: 'The apps RMA can drive on this computer.',
  agents: "What a chat's agent may do with other chats: workers, how many, on which apps.",
  'mcp-servers': 'Tools a chat can call.',
  plugins: "Each installed plugin's own settings. A secret stays with this computer.",
  models: 'Custom model endpoints on this computer, which a chat can run through.',
  browser: 'How the built-in browser searches, what it keeps on this computer, and where to clear it.',
  archived: 'Chats hidden on this computer.',
  confirmations: 'Manage project folders and choose whether to confirm chat moves.',
  'this-install': 'Your RMA version and updates.',
  diagnostics: 'Check your connection to the background service or reopen first-run setup.',
}

const GROUP_LABEL = Object.fromEntries(GROUPS.map((g) => [g.id, g.label]))

const ROWS = [
  row('new-tasks-harness', 'new-tasks', 'App', 'Which coding app runs the chat.', ['default', 'agent', 'cli', 'start', 'harness', 'app']),
  row('new-tasks-model', 'new-tasks', 'Model', 'Which model answers in the chat.', ['default', 'catalog']),
  row('new-tasks-effort', 'new-tasks', 'Effort', 'How much reasoning the model does before answering.', ['reasoning', 'tier', 'thinking', 'depth']),
  row('new-tasks-permission', 'new-tasks', 'Permission', 'When the app must ask before taking an action.', ['approval', 'ask', 'mode']),
  // Someone facing a language they cannot read types their own word for it.
  row('appearance-language', 'appearance', N_('Language'), N_('The language RMA shows.'), ['locale', 'translation', 'langue', 'idioma', 'Sprache', 'lingua', 'língua', 'язык', 'dil', 'bahasa', '语言', '語言', '言語', '언어', 'भाषा', 'ভাষা', 'ภาษา', 'لغة']),
  row('appearance-density', 'appearance', 'Compact density', 'Pulls the rows and gutters in.', ['spacing', 'layout', 'comfortable']),
  row('appearance-motion', 'appearance', 'Reduce motion', 'Turns off decorative motion and picker transitions.', ['animation', 'accessibility', 'transition']),
  row('appearance-privacy', 'appearance', 'Privacy mode', 'Blurs titles, paths, and the transcript for recordings.', ['blur', 'recording', 'stream', 'hide', 'screen']),
  row('appearance-sidebar-search', 'appearance', 'Use inline sidebar search', 'Filter chats and projects in the sidebar instead of opening app-wide search.', ['search mode', 'global search', 'command palette', 'ctrl k', 'cmd k']),
  row('appearance-sidebar-tools', 'appearance', 'Sidebar shortcuts', 'Choose and reorder the tools above Projects.', ['customize sidebar', 'navigation', 'hide tools', 'board', 'bots', 'skills', 'plugins', 'activity feed', 'automations', 'issues', 'machines']),

  // Project folders and the confirmation for moving chats between them.
  row('new-tasks-projects', 'confirmations', 'Project folders', 'The folders whose chats group under their project.', ['folder', 'workspace', 'group', 'remove project', 'unregister', 'delete']),
  row('confirmations-move', 'confirmations', 'Ask before moving a chat', 'A move to another project asks first, with what changes.', ['move', 'project', 'confirm', 'dialog', "don't show", 'ask', 'folder', 'drag']),

  row('startup-reopen', 'startup', 'Reopen', 'The view you left, or always New chat.', ['startup', 'last view', 'new chat', 'boot']),
  row('startup-launch', 'startup', 'Launch at login', 'Starts RMA when you sign in to this computer.', ['autostart', 'boot', 'windows']),
  row('startup-tray', 'startup', 'Keep running in the tray', 'Closing the window leaves RMA running.', ['background', 'close', 'quit', 'tray']),
  row('startup-above', 'startup', 'Keep above other windows', 'The window stays in front of other apps while RMA is open.', ['always on top', 'topmost', 'above', 'front', 'z-order', 'window']),

  row('startup-demo', 'startup', 'Try RMA with sample chats', 'Nothing is sent or saved.', ['demo', 'sample', 'example', 'preview', 'tour']),

  row('cloud-account', 'cloud', 'Account', "Your moreweb account and this device's place in it.", ['sign in', 'sign out', 'email', 'sync', 'device']),
  row('cloud-privacy', 'cloud', 'Privacy policy', 'How RMA handles account and device data.', ['privacy', 'personal data']),
  row('cloud-terms', 'cloud', 'Terms of service', 'The terms for RMA Cloud.', ['terms', 'legal']),
  row('cloud-account-deletion', 'cloud', 'Request account deletion', 'Ask BORATECH to delete your shared moreweb account, not just RMA.', ['delete account', 'erase data', 'remove account']),

  row('keyboard-stale', 'keyboard', 'Saved shortcut for an action this build no longer has', 'A key saved for an action that is gone, and the button that clears it.', ['shortcut', 'stale', 'unused', 'clear', 'saved']),
  // The bar's one button, and the only control in the section that changes
  // everything at once. It is on screen only while some key has been changed,
  // and the view hides this row with it (`absent`, SettingsView).
  row('keyboard-reset', 'keyboard', 'Reset every shortcut', 'Puts every key back to its default and touches nothing else.', ['reset', 'default', 'restore', 'shortcut', 'key', 'binding']),

  row('integration-mode-selector', 'integration-mode', 'RMA integration mode', 'Switch between Direct, Standard, and Ultra integration levels.', ['integration', 'mode', 'direct', 'standard', 'ultra', 'pure', 'power', 'minimal', 'plugins']),
  row('mcp-add', 'mcp-servers', 'Add an MCP server', 'Run a local command or connect over HTTP or SSE.', ['tool', 'add', 'command', 'server', 'stdio', 'headers', 'environment variables']),
  row('models-endpoint-add', 'models', 'Add a model endpoint', 'A base URL on this machine or network that lists models.', ['endpoint', 'gateway', 'custom', 'model', 'base url', 'relay', 'self-hosted']),

  row('install-version', 'this-install', 'RMA version', 'The build you are running.', ['about', 'build', 'release', 'update']),
  row('install-updates', 'this-install', 'Updates', 'Looks for a newer signed release, and installs it when you say so.', ['update', 'updates', 'upgrade', 'new version', 'release', 'check']),
  row('install-updates-play', 'this-install', 'Updates on Google Play', 'Google Play handles updates for this build.', ['update', 'upgrade', 'new version', 'check', 'play store']),
  row('install-updates-auto', 'this-install', 'Tell me when a new version is out', 'RMA asks GitHub for the newest release every 6 hours. Nothing about you is sent.', ['update', 'updates', 'automatic', 'look for updates', 'launch', 'check']),
  row('install-privacy', 'this-install', 'Privacy', 'No telemetry. What RMA connects to, and why.', ['telemetry', 'tracking', 'analytics', 'network', 'data']),
  row('daemon-connection', 'diagnostics', 'Connection', 'The background service the chats run through.', ['connect', 'connection', 'token', 'local']),
  row('daemon-connect', 'diagnostics', 'Connect by address', 'An RMA service you run yourself, by its address and access key.', ['connect', 'address', 'token', 'manual', 'elsewhere']),
  row('daemon-chats', 'diagnostics', 'Chats on record', 'Chats survive a restart of the background service; stopped ones can resume.', ['sessions', 'record', 'history', 'resume']),
  row('daemon-address', 'diagnostics', 'Service address', 'The local address this window talks to.', ['url', 'port', 'data', 'folder', 'path']),
  row('daemon-restart', 'diagnostics', 'Restart the background service', 'Stops running chats and starts the service again.', ['stop', 'start', 'daemon']),
  row('install-first-run', 'diagnostics', 'First-run steps', 'Shows them again. The chats stay.', ['onboarding', 'setup', 'replay', 'welcome']),

  // The built-in browser's own settings (the daemon keeps them, the open
  // browser reads them), then the four things it keeps on this computer. The
  // facts come first so a person can find out what is kept before they find
  // the buttons that take it back; each row says where the thing lives.
  // Clearing every site's data at once is offered only where the shell can
  // (Settings drops the row elsewhere), so no button does nothing.
  row('browser-search', 'browser', 'Search engine', 'What the address bar searches when you type words, not an address.', ['search', 'search engine', 'google', 'duckduckgo', 'bing', 'brave', 'startpage', 'address bar', 'omnibox']),
  row('browser-bookmarks-bar', 'browser', 'Show bookmarks bar', 'On every page. Off, it shows on the new tab page only.', ['bookmarks bar', 'bookmarks', 'bar', 'show', 'hide', 'toolbar']),
  row('browser-agent-tabs', 'browser', 'Give every chat my tabs and browser tools', 'Every chat can see your open tabs and use the browser. Off, only chats that already used the browser can. Running chats pick this up shortly.', ['agents', 'agent', 'tabs', 'open tabs', 'tell', 'chats', 'browser tools', 'note', 'tokens']),
  row('browser-startup', 'browser', 'On startup', 'Your tabs from last time come back as you left them (private tabs never do), or the browser starts on a new tab.', ['startup', 'on startup', 'session', 'restore', 'continue', 'tabs', 'last time', 'reopen', 'new tab']),
  row('browser-import', 'browser', 'Import from another browser', 'Bookmarks and history from Chrome, Edge, Brave, Firefox or Safari on this computer. Never sign-ins, passwords or site data.', ['import', 'chrome', 'edge', 'brave', 'firefox', 'safari', 'vivaldi', 'opera', 'bookmarks', 'history', 'migrate', 'move', 'switch']),
  row('browser-adblock', 'browser', 'Block ads and trackers', 'Off until you turn it on and pick a filter list. Nothing is downloaded before then.', ['ads', 'ad block', 'adblock', 'block ads', 'trackers', 'tracking', 'privacy', 'filter', 'easylist', 'easyprivacy']),
  row('browser-adblock-lists', 'browser', 'Filter lists', 'The lists ad blocking uses, each with its licence. None is picked until you pick one.', ['filter lists', 'lists', 'easylist', 'easyprivacy', 'licence', 'license', 'ads', 'trackers', 'download']),
  row('browser-adblock-sites', 'browser', 'Sites allowed to show ads', 'Nothing is blocked on these sites.', ['allow', 'allowed', 'whitelist', 'allowlist', 'exceptions', 'sites', 'ads', 'unblock']),
  row('browser-permissions', 'browser', 'Site permissions', 'What you told sites they may or may not use. Reset and the site asks again.', ['permissions', 'site permissions', 'camera', 'microphone', 'location', 'notifications', 'allow', 'block', 'reset', 'sites']),
  row('browser-bookmarks', 'browser', 'Bookmarks', 'Pages you keep on this computer. With it in Cloud they follow your account to your other devices; history never does.', ['bookmark', 'bookmarks', 'favourites', 'saved', 'star', 'kept', 'where', 'where kept']),
  row('browser-history', 'browser', 'History', 'Pages in history, on this computer only. A private tab is never recorded.', ['history', 'visited', 'pages', 'reading', 'record', 'private', 'where']),
  row('browser-profile', 'browser', 'Cookies and site data', "Cookies, site data and cache, shared by every tab on this computer. Clear one site from the browser's own menu.", ['cookies', 'cookie', 'site data', 'storage', 'cache', 'profile', 'sign out', 'clear']),
  row('browser-downloads', 'browser', 'Downloads', 'Files the tabs saved, in your Downloads folder. The list is the browser\'s own Downloads page.', ['downloads', 'download', 'files', 'saved', 'folder', 'where']),
  row('browser-history-clear', 'browser', 'Clear history', 'Empties the browser history. It asks once.', ['history', 'clear', 'delete', 'empty', 'forget', 'visited', 'erase']),
  row('browser-bookmarks-clear', 'browser', 'Clear bookmarks', 'Removes every kept page. It asks once.', ['bookmarks', 'bookmark', 'clear', 'remove', 'delete', 'empty', 'favourites']),
  row('browser-clear-data', 'browser', 'Clear browsing data', "History over a time range, and every site's cookies, site data and cached files.", ['clear', 'browsing data', 'cookies', 'cache', 'site data', 'history', 'sign out', 'delete', 'erase']),
  row('browser-downloads-open', 'browser', 'Show the last download', 'Opens the folder of the newest finished download.', ['downloads', 'download', 'open', 'show', 'reveal', 'folder', 'file']),
]

// Every action, the browser's too: Settings drops the Browser group's rows
// where there is no browser (its `absent` set).
const KEYBOARD = CATALOG.map((a) =>
  row(
    `keyboard-${a.id}`,
    'keyboard',
    a.label,
    `Shortcut in the ${GROUP_LABEL[a.group] ?? a.group} group.`,
    ['shortcut', 'hotkey', 'key', 'binding'],
  ),
)

// A section can be found by more than its own name: the words a person types
// for what lives inside it are the section's too, so "cookies" reaches the
// Browser tab before it reaches a row inside it.
const SECTION_TERMS = {
  'new-tasks': ['defaults', 'new tasks'],
  browser: ['history', 'cookies', 'bookmarks', 'downloads', 'clear', 'profile', 'search engine'],
  'this-install': ['this install', 'about', 'build', 'update'],
  diagnostics: ['daemon', 'sidecar', 'background service', 'first-run', 'onboarding'],
  confirmations: ['confirmations', 'move chat'],
  agents: ['agents', 'workers', 'subagents'],
  harnesses: ['coding apps', 'harness'],
  models: ['models', 'custom models', 'custom endpoint'],
  plugins: ['plugins', 'extension', 'api key', 'secret'],
}

// The feature folders' tabs, checked against every id the console's own
// lists already hold (the Vite plugin, vite.features.js, checks against the
// same lists). A feature that fails is left out whole; the tests and the
// build refuse to ship one, so this line only speaks while one is being
// written.
export const OWN_SETTINGS = Object.freeze({
  groups: OWN_GROUPS,
  sections: OWN_SECTIONS,
  keys: Object.freeze([...ROWS, ...KEYBOARD].map((entry) => entry.key)),
})
export const FEATURE_SETTINGS = buildSettingsRegistry(FEATURE_ENTRIES, OWN_SETTINGS)
if (FEATURE_SETTINGS.problems.length) {
  console.error(`[openremote] feature settings left out:\n${FEATURE_SETTINGS.problems.join('\n')}`)
}

// The features' new groups sit before About RMA; their tabs follow the
// console's own inside each group, in folder order.
export const SETTING_GROUPS = placeGroups(OWN_GROUPS, FEATURE_SETTINGS.groups)
export const SECTIONS = placeSections(SETTING_GROUPS, OWN_SECTIONS, FEATURE_SETTINGS.sections)

const SECTION_LABEL = Object.fromEntries(SECTIONS.map((s) => [s.id, s.label]))
const CATEGORY_BY_ID = Object.fromEntries(SETTING_GROUPS.map((group) => [group.id, group]))

// The section's own result points at the tab's element (data-stg="<id>").
const SECTION_ROWS = SECTIONS.map((s) => {
  const { label, previousLabel } = CATEGORY_BY_ID[s.group]
  const own = SECTION_TERMS[s.id] ?? FEATURE_SETTINGS.terms[s.id] ?? []
  const terms = [s.id, label, previousLabel, ...own].filter(Boolean)
  return row(s.id, s.id, s.label, BLURBS[s.id] ?? FEATURE_SETTINGS.blurbs[s.id] ?? '', terms)
})

export const SETTINGS_ENTRIES = [...SECTION_ROWS, ...ROWS, ...FEATURE_SETTINGS.rows, ...KEYBOARD]

/**
 * The rows whose list is daemon data, built from the same arrays the view
 * draws. Nothing here names a harness, a chat or a server: a seventh harness
 * is searchable the moment it appears in `harnesses`, and an archived chat is
 * findable while it is archived and gone the moment it is restored.
 *
 * - one row per harness (its own name, and whether it is installed);
 * - one row per MCP server;
 * - one row per archived chat, plus the section's own Restore and Delete
 *   actions while there is anything to act on (a query for "delete" should
 *   reach the control that deletes, not a fuzzy word in a detail line);
 * - for every harness that can run custom endpoints: its endpoint block, one
 *   row per endpoint that harness actually holds (by the person's name for it
 *   and by its base URL's host), and the row that says where its API key is
 *   set. `endpoints` is the list EndpointManager hands up, either one array or
 *   a map of harness id to array.
 * - one row per installed plugin that declares settings (Settings > Plugins >
 *   its name), and one per setting it declares. `plugins` is the list the
 *   view draws: `{ id, name, settings: [{ key, label, help, type }] }`.
 */
export function dynamicEntries({
  harnesses = null,
  mcpServers = null,
  archived = null,
  chats = {},
  endpoints = null,
  plugins = null,
} = {}) {
  const harnessList = Array.isArray(harnesses) ? harnesses : []
  const servers = Array.isArray(mcpServers) ? mcpServers : []
  const archivedRows = Array.isArray(archived) ? archived : []
  // The name the sidebar prints for the same chat, from the same reader: a
  // search row that said "A new task" where the list said something else would
  // be a second naming rule by the back door.
  const titleOf = (s) => chatTitle({ title: chats?.[s.id]?.title ?? s.title })

  const entries = [
    ...harnessList.map((h) => ({
      key: `harness-${h.id}`,
      section: 'harnesses',
      label: harnessName(h.id),
      detail: h.available ? 'Installed on this machine.' : 'This app is not installed on this machine.',
      terms: ['harness', 'app', 'apps', 'cli', 'install', 'update', 'upgrade', 'configure', 'agent', h.id],
    })),
    ...servers.map((p) => ({
      key: `mcp-${p.id}`,
      section: 'mcp-servers',
      label: p.name,
      detail: p.detail ?? 'An MCP server.',
      terms: ['mcp', 'server', 'tool'],
    })),
    ...archivedRows.map((s) => ({
      key: `archived-${s.id}`,
      section: 'archived',
      label: titleOf(s),
      detail: harnessName(s.harness),
      terms: ['archive', 'chat', 'restore', 'delete', 'hidden'],
    })),
  ]

  if (archivedRows.length > 0) {
    // The section's two actions, said in the words a person searches with.
    // They point at the section because each acts on a row inside it.
    entries.push(
      {
        key: 'archived-delete-action',
        section: 'archived',
        label: 'Delete an archived chat',
        detail: 'On the chat\'s own row under Archived chats. Synced copies go on each device\'s next sync.',
        terms: ['delete', 'remove', 'destroy', 'forget', 'archived', 'chat'],
      },
      {
        key: 'archived-restore-action',
        section: 'archived',
        label: 'Restore an archived chat',
        detail: 'On the chat\'s own row under Archived chats; it goes back to the list.',
        terms: ['restore', 'unarchive', 'unhide', 'archived', 'chat'],
      },
    )
  }

  for (const p of Array.isArray(plugins) ? plugins : []) {
    const slug = pluginSlug(p.id)
    entries.push({
      key: `plugin-${slug}`,
      section: 'plugins',
      label: p.name,
      detail: 'Its own settings.',
      terms: ['plugin', 'settings', p.id],
    })
    for (const s of p.settings ?? []) {
      entries.push({
        key: `plugin-${slug}-${s.key}`,
        section: 'plugins',
        label: `${s.label} (${p.name})`,
        detail: s.help ?? (s.type === 'secret' ? 'A secret: set or cleared, never shown.' : 'A plugin setting.'),
        terms: ['plugin', p.name, s.key, ...(s.type === 'secret' ? ['secret', 'key', 'token'] : [])],
      })
    }
  }

  for (const h of harnessList) {
    if (!h.custom_endpoint_supported) continue
    const name = harnessName(h.id)
    entries.push(
      {
        key: `models-${h.id}`,
        section: 'models',
        label: `Model endpoints for ${name}`,
        detail: 'Model endpoints this app can run through.',
        terms: ['endpoint', 'gateway', 'custom', 'model', 'relay', h.id],
      },
    )
    // One row per endpoint the table holds, by the name the person gave it and
    // by the host it points at: "my gateway" and "gateway.internal" are both
    // how they think of it, and neither is a harness or a section name.
    for (const entry of endpointRowsFor(h.id, endpoints)) {
      entries.push({
        key: `endpoint-${h.id}-${entry.id}`,
        section: 'models',
        label: text(entry.name) || 'Model endpoint',
        detail: [text(entry.base_url), entry.enabled === false ? 'Off' : null].filter(Boolean).join(' · '),
        terms: [
          'endpoint',
          'model endpoint',
          'model server',
          'gateway',
          name,
          h.id,
          hostOf(entry.base_url),
          text(entry.default_model),
        ].filter(Boolean),
      })
    }
    entries.push({
      key: `models-key-${h.id}`,
      section: 'models',
      // The key is typed on the endpoint's Edit row, which this lands near.
      label: `Endpoint API key (${name})`,
      detail: 'Set on the endpoint\'s Edit row. The daemon stores it; the console never shows it again.',
      terms: ['api key', 'key', 'token', 'secret', 'auth', 'endpoint', h.id],
    })
  }

  return entries
}

/** The host a base URL points at, for the search: "https://box:4000/v1" -> "box:4000". */
export function hostOf(baseUrl) {
  const url = text(baseUrl).trim()
  if (!url) return ''
  try {
    return new URL(url.includes('://') ? url : `http://${url}`).host
  } catch {
    return url.replace(/^[a-z]+:\/\//i, '').split('/')[0]
  }
}

/** One harness's endpoints, however the table's list reached the view. */
function endpointRowsFor(harnessId, endpoints) {
  const list = Array.isArray(endpoints) ? endpoints : endpoints?.[harnessId]
  return (Array.isArray(list) ? list : []).filter((entry) => entry && entry.id != null)
}

// Which searchable text matched, and how far down the row it sits: the
// label beats a keyword, a keyword beats the row's section name, and the
// detail line is the weakest.
const WEIGHT = { terms: -20, section: -30, detail: -40 }

function scoreEntry(query, entry, sectionText) {
  const scores = []
  const label = fuzzyScore(query, entry.label)
  if (label !== null) scores.push(label)
  for (const term of entry.terms) {
    const score = fuzzyScore(query, term)
    if (score !== null) scores.push(score + WEIGHT.terms)
  }
  const section = fuzzyScore(query, sectionText)
  if (section !== null) scores.push(section + WEIGHT.section)
  const detail = fuzzyScore(query, entry.detail)
  if (detail !== null) scores.push(detail + WEIGHT.detail)
  return scores.length ? Math.max(...scores) : null
}

// Coucou's window allows thirty, and the list scrolls past what is on screen.
export const RESULT_LIMIT = 30

/** Text as the search compares it: no case, no accents, no width forms. */
export function fold(value) {
  return String(value ?? '').normalize('NFKD').replace(/\p{M}/gu, '').toLowerCase()
}

// The words on screen and the English ones, so an English query still works in
// another language.
function bothWays(value) {
  const english = String(value ?? '')
  const shown = english ? t(english) : english
  return shown === english ? fold(english) : `${fold(english)} ${fold(shown)}`
}

function folded(entry) {
  return {
    key: entry.key,
    section: entry.section,
    label: bothWays(entry.label),
    detail: bothWays(entry.detail),
    terms: (entry.terms ?? []).map(bothWays),
  }
}

// A tab's group, by its name now and the one it had.
function groupText(sectionId) {
  const group = CATEGORY_BY_ID[SECTIONS.find((each) => each.id === sectionId)?.group]
  return `${bothWays(group?.label)} ${bothWays(group?.previousLabel)}`
}

/**
 * Every word typed must be somewhere on the entry. A tab whose name (and
 * group) hold them all comes first, then the rows by how many of the words
 * their own name holds, then by the fuzzy score.
 */
export function searchSettings(query, entries = SETTINGS_ENTRIES) {
  const words = fold(query).split(/\s+/).filter(Boolean)
  if (!words.length) return []
  const q = words.join(' ')
  const found = []
  entries.forEach((entry, index) => {
    const text = folded(entry)
    const section = bothWays(SECTION_LABEL[entry.section] ?? '')
    const all = [text.label, text.detail, ...text.terms, section].join(' ')
    if (!words.every((word) => all.includes(word))) return
    const box = entry.key === entry.section && words.every((word) => `${text.label} ${groupText(entry.section)}`.includes(word))
    // Tabs keep their own order among themselves.
    const named = box ? 0 : words.filter((word) => text.label.includes(word)).length
    // The whole query first, so a phrase keeps its strong score; else the
    // average of the words, which are each known to be somewhere.
    let score = scoreEntry(q, text, section)
    if (score === null) {
      score = words.reduce((sum, word) => sum + (scoreEntry(word, text, section) ?? 0), 0) / words.length
    }
    found.push({ entry, index, box, named, score })
  })
  return found
    .sort((a, b) => b.box - a.box || b.named - a.named || b.score - a.score || a.index - b.index)
    .slice(0, RESULT_LIMIT)
    .map((r) => r.entry)
}

// A phone sees the tabs marked `phone`; the web console every tab but the
// Browser and a feature's tabs marked `web: false`.
export function visibleSections(mobile, { web = false } = {}) {
  if (mobile) return SECTIONS.filter((s) => s.phone)
  if (web) return SECTIONS.filter((s) => s.id !== 'browser' && s.web !== false)
  return SECTIONS
}

export function visibleSettingGroups(mobile, opts = {}) {
  const sections = visibleSections(mobile, opts)
  return SETTING_GROUPS.map((group) => ({
    ...group,
    sections: sections.filter((section) => section.group === group.id),
  })).filter((group) => group.sections.length > 0)
}

export function settingLocation(sectionId) {
  const section = SECTIONS.find((entry) => entry.id === sectionId)
  if (!section) return sectionId
  const category = CATEGORY_BY_ID[section.group].label
  return category === section.label ? section.label : `${category} / ${section.label}`
}

// ---- the keyboard's share of the search ----

/**
 * The row Enter in the search field opens, or null when there is nothing to
 * open: Enter on an empty list must do nothing rather than act on the last
 * answer that was on screen.
 *
 * `highlighted` is the key of a row a roving highlight has landed on. The list
 * keeps no highlight of its own today (Down moves focus into the rows, and a
 * focused row is a button that answers its own Enter), so it is null and the
 * first result answers. A key that is not in `shown` is stale - the query
 * changed under it - and falls back to the first row rather than opening a row
 * the person can no longer see.
 */
export function resultToOpen(shown, highlighted = null) {
  const rows = Array.isArray(shown) ? shown : []
  if (!rows.length) return null
  if (highlighted != null) {
    const hit = rows.find((entry) => entry?.key === highlighted)
    if (hit) return hit
  }
  return rows[0] ?? null
}
