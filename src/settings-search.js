// Settings sections and the index behind the settings search. Pure - no
// React, no DOM - so the ranking is tested directly under node:test.
//
// One entry per settings row: the label and detail read as the row reads,
// and `terms` carry the words a person might search for instead (theme,
// shortcut, port). A new row on a page (settings-pages/) belongs here too, or
// the search cannot find it. Rows whose list is daemon data (harnesses, MCP
// servers, archived chats, model connections) are not written down here at
// all: `dynamicEntries` builds them from the same arrays the view draws, so
// a seventh harness or a new archived chat is searchable without an edit.
//
// A feature folder may add tabs of its own (src/features/<id>/settings.js,
// docs/feature-settings.md): its groups, sections, rows, blurbs and terms join
// the lists below, checked by src/features/settings-registry.js.

import { CATALOG, GROUPS } from './shortcuts.js'
import { scoreRow, wanted } from './text-match.js'
import { harnessName } from './harness-names.js'
import { settingRows } from './app-settings-pages.js'
import { PERMISSION_TOOLS } from './app-permissions.js'
import { text } from './shape.js'
import { chatLabel } from './bot-names.js'
import { pluginSlug } from './plugin-runtime.js'
import { FEATURE_ENTRIES } from '#feature-manifests'
import { featureOn } from './features/built-in.js'
import { buildSettingsRegistry, placeGroups, placeSections, row } from './features/settings-registry.js'

// Category order and section order are shared by the rail, the compact
// directory, and search. Section ids are stable even when labels change.
// SETTING_GROUPS and SECTIONS, below, add the feature folders' own.
// Each group is one tab in the rail and one page. A page may hold several
// sections that a person looks for together, each under its own title; subjects
// with nothing to do with each other never share one (docs/feature-settings.md).
// `rail` is the heading a tab sits under. `machine` marks a section a Machine
// keeps: the Machine picker is drawn once, on the first of them on a page.
const OWN_GROUPS = [
  { id: 'account', rail: 'General', label: 'Account', detail: 'Your moreweb sign-in, devices and policies' },
  { id: 'preferences', rail: 'General', label: 'Appearance', detail: 'Theme, density, motion and privacy', previousLabels: ['General', 'App preferences'] },
  { id: 'sidebar', rail: 'General', label: 'Sidebar', detail: 'Search and shortcuts' },
  { id: 'startup', rail: 'General', label: 'Startup & window', detail: 'What new chats start with, and how RMA opens and closes', phoneDetail: 'What new chats start with', previousLabels: ['Window & startup'] },
  { id: 'notifications', rail: 'General', label: 'Notifications', detail: 'Cards, desktop notifications, sounds and quiet hours', phoneDetail: 'What RMA tells you about' },
  { id: 'island', rail: 'General', label: 'Island', detail: 'The small window at the top of the screen' },
  { id: 'focus', rail: 'General', label: 'Focus timer', detail: 'Timed work with breaks', previousLabels: ['Focus', 'Focus & recap'] },
  { id: 'keyboard', rail: 'General', label: 'Keyboard shortcuts', detail: 'Keys for every action' },
  { id: 'projects', rail: 'Chats and Apps', label: 'Chats & projects', detail: 'Project folders, chats outside RMA and archived chats', phoneDetail: 'Project folders and archived chats' },
  { id: 'integrations', rail: 'Chats and Apps', label: 'Apps', detail: 'Your Apps, their accounts and sign-ins', previousLabels: ['Coding Apps', 'Apps & integrations'] },
  { id: 'agents', rail: 'Chats and Apps', label: 'Worker chats', detail: 'The chats a chat may start for itself', previousLabels: ['Agent delegation'] },
  { id: 'models', rail: 'Chats and Apps', label: 'Models', detail: 'What your Apps run on, and voice', previousLabels: ['Voice'] },
  { id: 'mcp-servers', rail: 'Chats and Apps', label: 'MCP servers', detail: 'Tools your chats can use' },
  { id: 'plugins', rail: 'Chats and Apps', label: 'Plugins', detail: "Each plugin's own settings", previousLabels: ['Extensions'] },
  { id: 'context', rail: 'Chats and Apps', label: 'Context', detail: 'What RMA adds to your chats' },
  { id: 'browser', rail: 'RMA', label: 'Browser', detail: 'Search, ad blocking, privacy, data and downloads' },
  { id: 'machine-mcp', rail: 'RMA', label: 'Other assistants', detail: 'Let other assistants use this computer', previousLabels: ['Machine MCP'] },
  { id: 'connected-apps', rail: 'RMA', label: 'Connected apps', detail: 'Apps that use RMA, and what each may do' },
  { id: 'support', rail: 'RMA', label: 'About', detail: 'Version, updates and diagnostics', previousLabels: ['About RMA'] },
]

const OWN_SECTIONS = [
  { id: 'cloud', label: 'Account', group: 'account', phone: true },
  { id: 'appearance', label: 'Appearance', group: 'preferences', phone: true },
  { id: 'sidebar', label: 'Sidebar', group: 'sidebar', phone: true },
  { id: 'startup', label: 'Startup', group: 'startup', phone: true },
  { id: 'window', label: 'Window', group: 'startup', phone: false, web: false },
  { id: 'keyboard', label: 'Keyboard shortcuts', group: 'keyboard', phone: false },
  { id: 'confirmations', label: 'Projects', group: 'projects', phone: true, machine: true },
  { id: 'native-history', label: 'Chats outside RMA', group: 'projects', phone: false, web: false },
  // Last: the list can be long.
  { id: 'archived', label: 'Archived chats', group: 'projects', phone: true, machine: true },
  { id: 'harnesses', label: 'Apps', group: 'integrations', phone: true, machine: true },
  { id: 'agents', label: 'Worker chats', group: 'agents', phone: true, machine: true },
  { id: 'models', label: 'Models', group: 'models', phone: true, machine: true },
  { id: 'mcp-servers', label: 'MCP servers', group: 'mcp-servers', phone: true, machine: true },
  { id: 'plugins', label: 'Plugins', group: 'plugins', phone: true },
  { id: 'context', label: 'Context', group: 'context', phone: false, web: false },
  { id: 'browser', label: 'Browsing & privacy', group: 'browser', phone: false, web: false },
  { id: 'browser-data', label: 'Data & downloads', group: 'browser', phone: false, web: false },
  { id: 'this-install', label: 'About', group: 'support', phone: true },
  { id: 'diagnostics', label: 'Diagnostics', group: 'support', phone: true, machine: true },
]

// A section's own search result: the tab itself is a destination, even
// before any of its rows have data to show.
const BLURBS = {
  appearance: 'How the console looks and moves.',
  sidebar: 'Choose how sidebar search works and which shortcuts appear above Projects.',
  startup: 'What new chats start with, and whether RMA starts with this computer.',
  window: 'What closing the window does, and whether it stays in front.',
  keyboard: 'Keys for every action.',
  cloud: 'Your account, your teams and this device.',
  harnesses: 'The apps RMA can drive on this computer.',
  agents: "What a chat's agent may do with other chats: workers, how many, on which apps.",
  'mcp-servers': 'Tools a chat can call.',
  plugins: "Each installed plugin's own settings. A secret stays with this computer.",
  models: 'What your Apps run on: their own models, your ChatGPT plan or your own server. Voice models too.',
  context: 'What RMA adds to chats on this computer: open tabs, plugin instructions and adding servers.',
  browser: 'Search engine, startup tabs, bookmarks bar, import, ad blocking and site permissions.',
  'browser-data': 'Bookmarks, history, cookies, site data and downloads stored on this computer.',
  archived: 'Chats hidden on this computer.',
  'native-history': 'Show chats you have in a terminal or an editor in your sidebar.',
  confirmations: 'Manage project folders and choose whether to confirm chat moves.',
  'this-install': 'Your RMA version, updates and first-run setup.',
  diagnostics: 'Check your connection to the background service, export diagnostics or back up state.',
}

const GROUP_LABEL = Object.fromEntries(GROUPS.map((g) => [g.id, g.label]))

const NEW_CHATS = 'startup-new-chats'
// The App manager's own entry for an App RMA does not list (HarnessManagerModal).
const ADD_APP = 'harness-__acp__'

const ROWS = [
  row('appearance-theme', 'appearance', 'Color theme', 'Use light, dark or the device appearance.', ['system', 'light mode', 'dark mode', 'color scheme']),
  row('appearance-density', 'appearance', 'Density', 'How close rows sit in the sidebar, Board, Machines, Teams and lists.', ['compact density', 'spacing', 'layout', 'comfortable']),
  row('appearance-motion', 'appearance', 'Reduce motion', 'Turns off decorative motion and picker transitions.', ['animation', 'accessibility', 'transition']),
  row('appearance-lock', 'appearance', 'App lock', 'Asks for your fingerprint, face or screen lock when you open RMA.', ['lock', 'biometric', 'fingerprint', 'face', 'unlock', 'pin', 'security', 'recent apps'], 'phone'),
  row('appearance-privacy', 'appearance', 'Privacy mode', 'Blurs titles, paths, and the transcript for recordings.', ['blur', 'recording', 'stream', 'hide', 'screen']),
  row('appearance-sidebar-search', 'sidebar', 'Use inline sidebar search', 'Filter chats and projects in the sidebar instead of opening app-wide search.', ['search mode', 'global search', 'command palette', 'ctrl k', 'cmd k']),
  row('appearance-sidebar-tools', 'sidebar', 'Sidebar shortcuts', 'Choose and reorder the tools above Projects.', ['customize sidebar', 'navigation', 'hide tools', 'board', 'bots', 'skills', 'plugins', 'activity feed', 'automations', 'issues', 'machines']),

  // Project folders and the confirmation for moving chats between them.
  row('new-tasks-projects', 'confirmations', 'Project folders', 'The folders whose chats group under their project.', ['folder', 'workspace', 'group', 'remove project', 'unregister', 'delete']),
  row('confirmations-move', 'confirmations', 'Ask before moving a chat', 'A move to another project asks first, with what changes.', ['move', 'project', 'confirm', 'dialog', "don't show", 'ask', 'folder', 'drag']),

  row(NEW_CHATS, 'startup', 'New chats start with', 'What you used last, or always the same App, model, effort and permission.', ['new chat defaults', 'defaults', 'default', 'new tasks', 'new chat', 'app', 'harness', 'agent', 'model', 'default model', 'effort', 'reasoning', 'permission', 'approval', 'star', 'starred setup', 'saved setup', 'preset', 'last used']),
  row('startup-launch', 'startup', 'Launch at login', 'Starts RMA when you sign in to this computer.', ['autostart', 'boot', 'windows'], 'desktop'),
  row('startup-tray', 'window', 'Keep running in the tray', 'Closing the window leaves RMA running.', ['background', 'close', 'quit', 'tray']),
  row('startup-above', 'window', 'Keep above other windows', 'The window stays in front of other apps while RMA is open.', ['always on top', 'topmost', 'above', 'front', 'z-order', 'window']),

  row('cloud-account', 'cloud', 'Account', "Your moreweb account and this device's place in it.", ['sign in', 'sign out', 'email', 'sync', 'device']),
  row('cloud-teams', 'cloud', 'Teams', 'Join a team or manage members and invitations.', ['team', 'members', 'invite', 'invitation']),
  row('cloud-devices', 'cloud', 'Devices', 'This device, and how many of your devices are online.', ['device list', 'machines', 'registered', 'online', 'version']),
  row('cloud-privacy', 'cloud', 'Privacy policy', 'How RMA handles account and device data.', ['privacy', 'personal data']),
  row('cloud-terms', 'cloud', 'Terms of service', 'The terms for RMA Cloud.', ['terms', 'legal']),
  row('cloud-account-deletion', 'cloud', 'Request account deletion', 'Ask BORATECH to delete your shared moreweb account, not just RMA.', ['delete account', 'erase data', 'remove account']),

  row('keyboard-stale', 'keyboard', 'Saved shortcut for an action this build no longer has', 'A key saved for an action that is gone, and the button that clears it.', ['shortcut', 'stale', 'unused', 'clear', 'saved']),
  // The bar's one button, and the only control in the section that changes
  // everything at once. It is on screen only while some key has been changed,
  // and its page hides this row with it (`absent`, usePageReport).
  row('keyboard-reset', 'keyboard', 'Reset every shortcut', 'Puts every key back to its default and touches nothing else.', ['reset', 'default', 'restore', 'shortcut', 'key', 'binding']),

  row('sign-in-pages', 'harnesses', 'Open sign-in pages automatically', 'Signing in to an App opens your default browser without asking.', ['browser', 'account', 'sign in', 'login', 'link', 'copy', 'launch', 'oauth']),
  row('integration-mode-selector', 'harnesses', 'Use Apps without RMA’s tools', 'Turns off worker chats, plugins, MCP servers and browser tools in chats.', ['integration mode', 'integration', 'mode', 'direct', 'standard', 'ultra', 'pure', 'minimal', 'plugins']),
  row(ADD_APP, 'harnesses', 'Add another App', 'Run an App RMA does not list, over ACP.', ['custom acp', 'acp', 'agent client protocol', 'custom app', 'local config', 'add app']),
  row('mcp-add', 'mcp-servers', 'Add a server', 'Run a local command or connect over HTTP or SSE.', ['tool', 'add', 'command', 'server', 'stdio', 'headers', 'environment variables']),
  row('context-tab-notes', 'context', 'Open tab notes', 'Tells a chat that uses the browser which tabs are open.', ['open tabs', 'tabs', 'browser', 'note', 'context', 'tokens', 'prompt']),
  row('context-plugin-instructions', 'context', 'Plugin instructions', 'Lets your plugins add text to a chat.', ['plugins', 'hooks', 'session start', 'context', 'tokens', 'prompt']),
  row('context-add-servers', 'context', 'Add servers', 'Lets chats add a server to RMA over SSH when you ask.', ['ssh', 'server', 'servers', 'machine', 'machines', 'vps', 'remote', 'context', 'agents']),
  row('context-reset', 'context', 'Reset context to default', 'Puts what RMA adds to chats back as it came.', ['reset', 'default', 'restore', 'context']),
  row('models-manage', 'models', 'Models you added', 'Your ChatGPT plan and servers, their models and keys.', ['endpoint', 'model endpoint', 'api key', 'manage models']),
  row('voice-servers', 'models', 'Voice models', 'Speech to text and text to speech for plugins like Dictation.', ['speech to text', 'text to speech', 'dictation', 'whisper', 'transcribe', 'transcription', 'tts', 'stt', 'microphone', 'voice', 'speech']),
  row('models-connect', 'models', 'Add models', 'ChatGPT, or a server on this computer or network.', ['endpoint', 'gateway', 'custom', 'model', 'base url', 'relay', 'self-hosted', 'ollama', 'lm studio', 'chatgpt', 'openai compatible'], 'desktop'),

  row('install-version', 'this-install', 'RMA version', 'The build you are running.', ['about', 'build', 'release', 'update']),
  row('install-updates', 'this-install', 'Updates', 'Looks for a newer signed release, and installs it when you say so.', ['update', 'updates', 'upgrade', 'new version', 'release', 'check'], 'desktop'),
  row('install-updates-play', 'this-install', 'Updates on Google Play', 'Google Play handles updates for this build.', ['update', 'upgrade', 'new version', 'check', 'play store']),
  row('install-updates-auto', 'this-install', 'Look for updates automatically', 'On launch and every 2 hours. Installing still waits for you.', ['update', 'updates', 'automatic', 'launch', 'check'], 'desktop'),
  row('daemon-connection', 'diagnostics', 'Connection', 'The background service the chats run through.', ['connect', 'connection', 'token', 'local']),
  row('daemon-connect', 'diagnostics', 'Connect by address', 'An RMA service you run yourself, by its address and access key.', ['connect', 'address', 'token', 'manual', 'elsewhere'], 'desktop'),
  row('daemon-chats', 'diagnostics', 'Chats on record', 'Chats survive a restart of the background service; stopped ones can resume.', ['sessions', 'record', 'history', 'resume']),
  row('daemon-address', 'diagnostics', 'Service address', 'The local address this window talks to.', ['url', 'port', 'data', 'folder', 'path'], 'desktop'),
  row('daemon-restart', 'diagnostics', 'Restart the background service', 'Stops running chats and starts the service again.', ['stop', 'start', 'daemon'], 'desktop'),
  row('install-first-run', 'this-install', 'First-run steps', 'Shows them again. The chats stay.', ['onboarding', 'setup', 'replay', 'welcome'], 'desktop'),

  // The built-in browser's own settings (the daemon keeps them, the open
  // browser reads them), then the four things it keeps on this computer. The
  // facts come first so a person can find out what is kept before they find
  // the buttons that take it back; each row says where the thing lives.
  // Clearing every site's data at once is offered only where the shell can
  // (Settings drops the row elsewhere), so no button does nothing.
  row('browser-open-links', 'browser', 'Open links in', 'Where web links in chats and menus open when you click them.', ['links', 'open links', 'external', 'default browser', 'built-in browser', 'browser', 'click', 'url']),
  row('browser-search', 'browser', 'Search engine', 'What the address bar searches when you type words, not an address.', ['search', 'search engine', 'google', 'duckduckgo', 'bing', 'brave', 'startpage', 'address bar', 'omnibox']),
  row('browser-bookmarks-bar', 'browser', 'Show bookmarks bar', 'On every page. Off, it shows on the new tab page only.', ['bookmarks bar', 'bookmarks', 'bar', 'show', 'hide', 'toolbar']),
  row('browser-agent-tabs', 'browser', 'Give every chat my tabs and browser tools', 'Every chat can see your open tabs and use the browser. Off, only chats that already used the browser can. Running chats pick this up shortly.', ['agents', 'agent', 'tabs', 'open tabs', 'tell', 'chats', 'browser tools', 'note', 'tokens']),
  row('browser-startup', 'browser', 'On startup', 'Your tabs from last time come back as you left them (private tabs never do), or the browser starts on a new tab.', ['startup', 'on startup', 'session', 'restore', 'continue', 'tabs', 'last time', 'reopen', 'new tab']),
  row('browser-import', 'browser', 'Import from another browser', 'Bookmarks and history from Chrome, Edge, Brave, Firefox or Safari on this computer. Never sign-ins, passwords or site data.', ['import', 'chrome', 'edge', 'brave', 'firefox', 'safari', 'vivaldi', 'opera', 'bookmarks', 'history', 'migrate', 'move', 'switch']),
  row('browser-adblock', 'browser', 'Block ads and trackers', 'Off until you turn it on and pick a filter list. Nothing is downloaded before then.', ['ads', 'ad block', 'adblock', 'block ads', 'trackers', 'tracking', 'privacy', 'filter', 'easylist', 'easyprivacy']),
  row('browser-adblock-lists', 'browser', 'Filter lists', 'The lists ad blocking uses, each with its licence. None is picked until you pick one.', ['filter lists', 'lists', 'easylist', 'easyprivacy', 'licence', 'license', 'ads', 'trackers', 'download']),
  row('browser-adblock-sites', 'browser', 'Sites allowed to show ads', 'Nothing is blocked on these sites.', ['allow', 'allowed', 'whitelist', 'allowlist', 'exceptions', 'sites', 'ads', 'unblock']),
  row('browser-permissions', 'browser', 'Site permissions', 'What you told sites they may or may not use. Reset and the site asks again.', ['permissions', 'site permissions', 'camera', 'microphone', 'location', 'notifications', 'allow', 'block', 'reset', 'sites']),
  row('browser-bookmarks', 'browser-data', 'Bookmarks', 'Pages you keep on this computer. With it in Cloud they follow your account to your other devices; history never does.', ['bookmark', 'bookmarks', 'favourites', 'saved', 'star', 'kept', 'where', 'where kept']),
  row('browser-history', 'browser-data', 'History', 'Pages in history, on this computer only. A private tab is never recorded.', ['history', 'visited', 'pages', 'reading', 'record', 'private', 'where']),
  row('browser-profile', 'browser-data', 'Cookies and site data', "Cookies, site data and cache, shared by every tab on this computer. Clear one site from the browser's own menu.", ['cookies', 'cookie', 'site data', 'storage', 'cache', 'profile', 'sign out', 'clear']),
  row('browser-downloads', 'browser-data', 'Downloads', 'Files the tabs saved, in your Downloads folder. The list is the browser\'s own Downloads page.', ['downloads', 'download', 'files', 'saved', 'folder', 'where']),
  row('browser-history-clear', 'browser-data', 'Clear history', 'Empties the browser history. It asks once.', ['history', 'clear', 'delete', 'empty', 'forget', 'visited', 'erase']),
  row('browser-bookmarks-clear', 'browser-data', 'Clear bookmarks', 'Removes every kept page. It asks once.', ['bookmarks', 'bookmark', 'clear', 'remove', 'delete', 'empty', 'favourites']),
  row('browser-clear-data', 'browser-data', 'Clear browsing data', "History over a time range, and every site's cookies, site data and cached files.", ['clear', 'browsing data', 'cookies', 'cache', 'site data', 'history', 'sign out', 'delete', 'erase']),
  row('browser-downloads-open', 'browser-data', 'Show the last download', 'Opens the folder of the newest finished download.', ['downloads', 'download', 'open', 'show', 'reveal', 'folder', 'file']),
]

// Settings that live on another screen, beside what they change. `view` is the
// popup that holds them; a search opens it at the row.
export const VIEW_ROWS = [
  { ...row('recap-history', 'metrics', 'Keep a weekly history', 'Keep counts and project folder names on this computer for 12 weeks. No prompts, commands or file contents.', ['week in review', 'weekly summary', 'weekly history', 'recap', 'metrics'], 'desktop'), view: 'metrics' },
  { ...row('recap-clear', 'metrics', 'Clear weekly history', 'Remove the counts and project names already saved. Keep your preferences.', ['week in review', 'delete history', 'recap', 'metrics'], 'desktop'), view: 'metrics' },
]

// Every action, the browser's too: the Keyboard page drops the Browser group's
// rows where there is no browser (`absent`, usePageReport).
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
  cloud: ['cloud account', 'account & devices', 'sign in'],
  sidebar: ['navigation', 'shortcuts', 'inline search', 'sidebar tools', 'customize sidebar'],
  browser: ['history', 'cookies', 'bookmarks', 'downloads', 'clear', 'profile', 'search engine', 'adblock', 'ad block', 'permissions', 'import'],
  'browser-data': ['browser', 'history', 'cookies', 'bookmarks', 'downloads', 'clear', 'profile', 'cache', 'site data'],
  'this-install': ['this install', 'version & updates', 'about', 'about & support', 'build', 'update', 'first-run', 'onboarding'],
  diagnostics: ['daemon', 'sidecar', 'background service', 'logs', 'backup'],
  confirmations: ['confirmations', 'move chat'],
  startup: ['launch at login', 'start with', 'reopen', 'last view', 'boot'],
  window: ['tray', 'always on top', 'close'],
  'native-history': ['native history', 'history', 'past chats', 'terminal', 'editor', 'claude code', 'codex', 'chats running outside RMA', 'island'],
  agents: ['agents', 'delegation', 'workers', 'subagents', 'team limits', 'worker levels', 'worker permissions', 'worktree'],
  harnesses: ['coding apps', 'harness', 'app accounts', 'app sign-ins', 'provider sign-ins'],
  models: ['speech', 'dictation', 'model endpoints', 'custom models', 'custom endpoint'],
  plugins: ['plugins', 'plugin settings', 'extension', 'api key', 'secret'],
}

// The feature folders' tabs, checked against every id the console's own
// lists already hold (the Vite plugin, vite.features.js, checks against the
// same lists). A feature that fails is left out whole; the tests and the
// build refuse to ship one, so this line only speaks while one is being
// written.
export const OWN_SETTINGS = Object.freeze({
  groups: OWN_GROUPS,
  sections: OWN_SECTIONS,
  keys: Object.freeze([...ROWS, ...VIEW_ROWS, ...KEYBOARD].map((entry) => entry.key)),
})
export const FEATURE_SETTINGS = buildSettingsRegistry(FEATURE_ENTRIES, OWN_SETTINGS)
if (FEATURE_SETTINGS.problems.length) {
  console.error(`[openremote] feature settings left out:\n${FEATURE_SETTINGS.problems.join('\n')}`)
}

// The features' new groups sit after Plugins, before Browser; their tabs follow the
// console's own inside each group, in folder order, `last` ones at the end.
export const SETTING_GROUPS = placeGroups(OWN_GROUPS, FEATURE_SETTINGS.groups)
export const SECTIONS = placeSections(SETTING_GROUPS, OWN_SECTIONS, FEATURE_SETTINGS.sections)

const SECTION_LABEL = Object.fromEntries(SECTIONS.map((s) => [s.id, s.label]))
const CATEGORY_BY_ID = Object.fromEntries(SETTING_GROUPS.map((group) => [group.id, group]))

// The section's own result points at the tab's element (data-stg="<id>").
const SECTION_ROWS = SECTIONS.map((s) => {
  const { label, previousLabels = [] } = CATEGORY_BY_ID[s.group]
  const own = SECTION_TERMS[s.id] ?? FEATURE_SETTINGS.terms[s.id] ?? []
  const terms = [s.id, label, ...previousLabels, ...own].filter(Boolean)
  return row(s.id, s.id, s.label, BLURBS[s.id] ?? FEATURE_SETTINGS.blurbs[s.id] ?? '', terms)
})

export const SETTINGS_ENTRIES = [...SECTION_ROWS, ...ROWS, ...FEATURE_SETTINGS.rows, ...VIEW_ROWS, ...KEYBOARD]

// Pages that joined another one: where a link to the page itself leads.
const RETIRED_SECTIONS = {
  'new-tasks': { section: 'startup', key: NEW_CHATS },
  voice: { section: 'models', key: 'voice-servers' },
  'integration-mode': { section: 'harnesses', key: 'integration-mode-selector' },
  recap: { view: 'metrics', key: 'recap-history' },
  metrics: { view: 'metrics', key: 'recap-history' },
}
// Rows that are gone, and what answers for each now.
const RETIRED_KEYS = {
  'startup-reopen': { section: 'startup', key: null },
  'island-outside': { section: 'native-history', key: null },
}
const ROW_BY_KEY = new Map([...ROWS, ...FEATURE_SETTINGS.rows, ...VIEW_ROWS].map((entry) => [entry.key, entry]))

/**
 * Where a link leads now: `{ section, key }`, or `{ view, key }` for a setting
 * that lives on another screen. A row is found wherever it moved to, so an old
 * link needs no entry here unless its page or its row is gone.
 */
export function settingTarget(target) {
  if (!target) return target
  const { section: _section, key: _key, view: _view, ...rest } = target
  if (Object.hasOwn(RETIRED_KEYS, target.key ?? '')) return { ...rest, ...RETIRED_KEYS[target.key] }
  const moved = ROW_BY_KEY.get(target.key)
  if (moved?.view) return { ...rest, view: moved.view, key: moved.key }
  if (moved) return moved.section === target.section ? target : { ...rest, section: moved.section, key: moved.key }
  if (Object.hasOwn(RETIRED_SECTIONS, target.section ?? '')) return { ...rest, ...RETIRED_SECTIONS[target.section] }
  return target
}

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
 * - one row per model connection, by the person's name for it and by its
 *   address or account. `connections` is the machine's list.
 * - one row per installed plugin that declares settings (Settings > Plugins >
 *   its name), and one per setting it declares. `plugins` is the list the
 *   view draws: `{ id, name, settings: [{ key, label, help, type }] }`.
 */
export function dynamicEntries({
  harnesses = null,
  mcpServers = null,
  archived = null,
  chats = {},
  connections = null,
  plugins = null,
} = {}) {
  const harnessList = Array.isArray(harnesses) ? harnesses : []
  const servers = Array.isArray(mcpServers) ? mcpServers : []
  const archivedRows = Array.isArray(archived) ? archived : []
  // The name the sidebar prints for the same chat, from the same reader: a
  // search row that said "A new task" where the list said something else would
  // be a second naming rule by the back door.
  const titleOf = (s) => chatLabel(s, chats?.[s.id])

  const entries = [
    ...harnessList.map((h) => ({
      key: `harness-${h.id}`,
      section: 'harnesses',
      label: harnessName(h.id),
      detail: h.available ? 'Installed on this machine.' : 'This app is not installed on this machine.',
      terms: ['harness', 'app', 'apps', 'cli', 'install', 'update', 'upgrade', 'configure', 'agent', h.id],
    })),
    // What can be set on that App's page, by the words its rows have.
    ...harnessList.filter((h) => h.available).flatMap((h) => settingRows(h.id)
      .filter((row) => row.label && !['tools', 'file'].includes(row.kind))
      .map((row) => ({
        key: `harness-${h.id}/${row.label}`,
        section: 'harnesses',
        label: row.label,
        detail: `${harnessName(h.id)} setting`,
        terms: [h.id, ...(row.kind === 'permissions' ? ['permission', 'approval', ...PERMISSION_TOOLS.map(([, label]) => label)] : row.path ?? []).map(String)],
      }))),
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

  // "my gateway" and "gateway.internal" are both how a person thinks of it.
  for (const entry of Array.isArray(connections) ? connections : []) {
    if (entry?.id == null) continue
    const where = entry.kind === 'chatgpt' ? text(entry.account_label) : hostOf(entry.base_url)
    entries.push({
      key: `connection-${entry.id}`,
      section: 'models',
      label: text(entry.name) || 'Model source',
      detail: [where, entry.enabled === false ? 'Off' : null].filter(Boolean).join(' · '),
      terms: ['endpoint', 'model source', 'model server', 'gateway', where].filter(Boolean),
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

/**
 * The rows that match, the best first: the label, then the words a person might
 * use for it and its section, then its description. Several words may each be
 * in another of those ("install claude"). Ranked as Search everything is
 * (text-match.js), so letters that only follow each other are no match.
 */
export function searchSettings(typed, entries = SETTINGS_ENTRIES) {
  const query = wanted(typed)
  if (!query) return []
  return entries
    .map((entry, index) => ({ entry, index, score: scoreRow(query, entry.label, [...entry.terms, SECTION_LABEL[entry.section]], [entry.detail]) }))
    .filter(({ score }) => score != null)
    .sort((a, b) => b.score - a.score || a.index - b.index)
    .map(({ entry }) => entry)
}

// A phone sees the tabs marked `phone`; the web console every tab not marked
// `web: false`. A built-in plugin's tabs go while it is off
// (docs/plugins/built-in.md).
export function visibleSections(mobile, { web = false } = {}) {
  const on = SECTIONS.filter((s) => featureOn(FEATURE_SETTINGS.owners.get(s.id)))
  if (mobile) return on.filter((s) => s.phone)
  if (web) return on.filter((s) => s.web !== false)
  return on
}

export function visibleSettingGroups(mobile, opts = {}) {
  const visible = visibleSections(mobile, opts)
  return SETTING_GROUPS.map((group) => {
    const sections = visible.filter((section) => section.group === group.id)
    // A page this console draws one part of is named for that part.
    return { ...group, sections, label: sections.length === 1 ? sections[0].label : group.label }
  }).filter((group) => group.sections.length > 0)
}

/** Where a result is, in the words of the page. `groups` are the ones this console shows. */
export function settingLocation(sectionId, groups = SETTING_GROUPS) {
  const view = VIEW_ROWS.find((entry) => entry.section === sectionId)
  if (view) return 'Metrics / Week in review'
  const section = SECTIONS.find((entry) => entry.id === sectionId)
  if (!section) return sectionId
  const category = (groups.find(({ id }) => id === section.group) ?? CATEGORY_BY_ID[section.group]).label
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
