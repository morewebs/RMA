import assert from 'node:assert/strict'
import test from 'node:test'
import { opensPopup, popupFor } from './popups.js'
import {
  SECTIONS,
  SETTING_GROUPS,
  SETTINGS_ENTRIES,
  VIEW_ROWS,
  dynamicEntries,
  hostOf,
  resultToOpen,
  searchSettings,
  settingLocation,
  settingTarget,
  visibleSettingGroups,
  visibleSections,
} from './settings-search.js'

test('section ids are unique and every entry points at one', () => {
  const ids = new Set(SECTIONS.map((s) => s.id))
  assert.equal(ids.size, SECTIONS.length)
  for (const entry of SETTINGS_ENTRIES) {
    assert.ok(ids.has(entry.section) || entry.view, `${entry.key} points at ${entry.section}`)
  }
  assert.deepEqual(SETTINGS_ENTRIES.filter((entry) => entry.view), VIEW_ROWS)
  assert.ok(VIEW_ROWS.every((entry) => entry.view === 'metrics' && !ids.has(entry.section)))
  const keys = new Set(SETTINGS_ENTRIES.map((e) => e.key))
  assert.equal(keys.size, SETTINGS_ENTRIES.length, 'entry keys are unique')
})

test('what new chats start with is found by its name and by its old page', () => {
  for (const query of ['new chats start with', 'defaults', 'new chat defaults', 'new tasks', 'starred setup', 'default model']) {
    assert.equal(searchSettings(query, SETTINGS_ENTRIES)[0].key, 'startup-new-chats', query)
  }
})

test('a link to the old New chat defaults page lands on the setting', () => {
  const now = { section: 'startup', key: 'startup-new-chats' }
  assert.deepEqual(settingTarget({ section: 'new-tasks' }), now)
  assert.deepEqual(settingTarget({ section: 'new-tasks', key: 'new-tasks-model' }), now)
  assert.deepEqual(settingTarget({ section: 'new-tasks', key: 'new-tasks-projects' }), { section: 'confirmations', key: 'new-tasks-projects' })
  assert.deepEqual(settingTarget({ section: 'models' }), { section: 'models' })
  assert.equal(settingTarget(null), null)
})

test('a link to a page or a row that is gone lands on what answers for it now', () => {
  for (const [link, now] of [
    [{ section: 'voice' }, { section: 'models', key: 'voice-servers' }],
    [{ section: 'voice', key: 'voice-servers' }, { section: 'models', key: 'voice-servers' }],
    [{ section: 'integration-mode' }, { section: 'harnesses', key: 'integration-mode-selector' }],
    [{ section: 'integration-mode', key: 'integration-mode-selector' }, { section: 'harnesses', key: 'integration-mode-selector' }],
    [{ section: 'startup', key: 'startup-reopen' }, { section: 'startup', key: null }],
    [{ section: 'startup', key: 'startup-tray' }, { section: 'window', key: 'startup-tray' }],
    [{ section: 'island', key: 'island-outside' }, { section: 'native-history', key: null }],
    [{ section: 'recap' }, { view: 'metrics', key: 'recap-history' }],
    [{ section: 'recap', key: 'recap-clear' }, { view: 'metrics', key: 'recap-clear' }],
  ]) assert.deepEqual(settingTarget(link), now, JSON.stringify(link))
  // A page that joined another keeps its id, so its links need no rule.
  for (const id of ['window', 'sounds', 'notify-quiet', 'archived', 'native-history', 'browser-data', 'diagnostics', 'machine-mcp', 'agents']) {
    assert.ok(SECTIONS.some((section) => section.id === id), id)
    assert.deepEqual(settingTarget({ section: id }), { section: id })
  }
})

test('asking for a view opens the popup that holds it now', () => {
  assert.deepEqual(popupFor('account'), { name: 'settings', options: { section: 'cloud' } })
  assert.deepEqual(popupFor('settings', { section: 'recap' }), { name: 'metrics', options: { key: 'recap-history' } })
  assert.deepEqual(popupFor('settings', { section: 'metrics', key: 'recap-clear' }), { name: 'metrics', options: { key: 'recap-clear' } })
  assert.deepEqual(popupFor('settings', { section: 'voice' }), { name: 'settings', options: { section: 'voice' } }, 'Settings resolves its own')
  assert.deepEqual(popupFor('settings'), { name: 'settings', options: {} })
  assert.deepEqual(popupFor('mobile'), { name: 'mobile', options: {} })
})

test('every section sits in a declared group and no group is empty', () => {
  const groupIds = new Set(SETTING_GROUPS.map((g) => g.id))
  for (const section of SECTIONS) {
    assert.ok(groupIds.has(section.group), `${section.id} names ${section.group}`)
  }
  for (const group of SETTING_GROUPS) {
    assert.ok(
      SECTIONS.some((section) => section.group === group.id),
      `${group.label} owns a section`,
    )
  }
})

test('service controls live in Diagnostics, under version and updates', () => {
  assert.equal(
    SECTIONS.some((section) => section.id === 'daemon'),
    false,
    'there is no Daemon tab to keep in step',
  )
  for (const key of [
    'daemon-connection',
    'daemon-connect',
    'daemon-chats',
    'daemon-address',
    'daemon-restart',
  ]) {
    const entry = SETTINGS_ENTRIES.find((e) => e.key === key)
    assert.ok(entry, `${key} is indexed`)
    assert.equal(entry.section, 'diagnostics', `${key} points into Diagnostics`)
  }
  assert.equal(settingLocation('diagnostics'), 'About / Diagnostics')
  assert.equal(SETTINGS_ENTRIES.find((e) => e.key === 'install-version').section, 'this-install')
})

test('an empty or whitespace query matches nothing', () => {
  assert.deepEqual(searchSettings(''), [])
  assert.deepEqual(searchSettings('   '), [])
})

test('an exact row label outranks a mention in another row', () => {
  const hits = searchSettings('reduce motion')
  assert.equal(hits[0].key, 'appearance-motion')
})

test('a synonym finds the row that means it', () => {
  const hotkeys = searchSettings('hotkey')
  assert.ok(hotkeys.length > 0)
  assert.equal(hotkeys[0].section, 'keyboard')
  assert.equal(searchSettings('blur')[0].key, 'appearance-privacy')
})

test('a section name opens that section first', () => {
  assert.equal(searchSettings('archived')[0].key, 'archived')
  // "Daemon" still reaches service controls even though the label is
  // Diagnostics, and the section itself answers too.
  const daemon = searchSettings('daemon')
  assert.ok(daemon.length > 0, 'the word still finds something')
  assert.equal(daemon[0].section, 'diagnostics')
  assert.ok(
    daemon.some((entry) => entry.key === 'diagnostics'),
    'the section itself answers "daemon" too',
  )
})

test('a word that names settings leaves out rows that only share its letters', () => {
  const labels = searchSettings('motion').map((e) => e.label)
  assert.equal(labels[0], 'Reduce motion')
  assert.ok(!labels.includes('Clear bookmarks'))
  for (const letters of ['reduc motn', 'clbk', 'foot', 'thm']) assert.deepEqual(searchSettings(letters), [], letters)
})

test('every name and every other word for a setting finds it, from its first letters on', () => {
  for (const entry of SETTINGS_ENTRIES) {
    for (const words of [entry.label, ...entry.terms]) {
      assert.ok(searchSettings(words).includes(entry), `${words} finds ${entry.key}`)
      const start = words.split(/\s+/)[0].slice(0, 4)
      assert.ok(searchSettings(start).includes(entry), `${start} finds ${entry.key}`)
    }
  }
})

test('nonsense matches nothing rather than guessing', () => {
  assert.deepEqual(searchSettings('zzzxq'), [])
})

test('desktop-only settings are not listed on phone or web', () => {
  const desktop = visibleSections(false)
  assert.deepEqual(desktop, SECTIONS)
  for (const remote of [visibleSections(true), visibleSections(false, { web: true })]) {
    const ids = remote.map((s) => s.id)
    assert.ok(ids.includes('appearance'), 'shared preferences remain reachable')
    assert.ok(!ids.includes('browser'), 'a remote console does not manage desktop tabs')
  }
  assert.ok(VIEW_ROWS.every((entry) => entry.only === 'desktop'), 'weekly history is local to the desktop console')
})

test('both layouts share the same destinations without exposing empty categories', () => {
  const desktop = visibleSettingGroups(false)
  assert.deepEqual(desktop.map(({ id }) => id), ['account', 'preferences', 'sidebar', 'startup', 'notifications', 'island', 'focus', 'keyboard', 'projects', 'integrations', 'agents', 'models', 'mcp-servers', 'plugins', 'context', 'browser', 'machine-mcp', 'connected-apps', 'support'])
  assert.deepEqual(desktop.map(({ label }) => label), ['Account', 'Appearance', 'Sidebar', 'Startup & window', 'Notifications', 'Island', 'Focus timer', 'Keyboard shortcuts', 'Chats & projects', 'Apps', 'Worker chats', 'Models', 'MCP servers', 'Plugins', 'Context', 'Browser', 'Other assistants', 'Connected apps', 'About'])
  assert.deepEqual([...new Set(desktop.map(({ rail }) => rail))], ['General', 'Chats and Apps', 'RMA'])
  assert.deepEqual(desktop.flatMap(({ sections }) => sections), SECTIONS)
  const phone = visibleSettingGroups(true)
  assert.deepEqual(phone.map(({ id }) => id), ['account', 'preferences', 'sidebar', 'startup', 'notifications', 'projects', 'integrations', 'agents', 'models', 'mcp-servers', 'plugins', 'connected-apps', 'support'])
  assert.deepEqual(phone.flatMap(({ sections }) => sections), visibleSections(true))
  const web = visibleSettingGroups(false, { web: true })
  assert.deepEqual(web.map(({ id }) => id), ['account', 'preferences', 'sidebar', 'startup', 'notifications', 'keyboard', 'projects', 'integrations', 'agents', 'models', 'mcp-servers', 'plugins', 'connected-apps', 'support'])
  // Window is the desktop's, so elsewhere the page is only about starting.
  for (const groups of [phone, web]) {
    assert.equal(groups.find(({ id }) => id === 'startup').label, 'Startup')
    assert.equal(settingLocation('startup', groups), 'Startup')
  }
  assert.equal(settingLocation('startup'), 'Startup & window / Startup')
  assert.equal(searchSettings('Coding Apps')[0].section, 'harnesses')
  assert.equal(settingLocation('models'), 'Models')
  assert.equal(settingLocation('sidebar'), 'Sidebar')
  assert.equal(settingLocation('mcp-servers'), 'MCP servers')
  assert.equal(settingLocation('plugins'), 'Plugins')
  assert.equal(settingLocation('cloud'), 'Account')
  assert.equal(settingLocation('browser'), 'Browser / Browsing & privacy')
  assert.equal(settingLocation('browser-data'), 'Browser / Data & downloads')
  assert.equal(settingLocation('metrics'), 'Metrics / Week in review')
})

test('only parts a person looks for together share a page, and every page is under a heading', () => {
  // MCP servers, Plugins and Other assistants stay apart: tools a chat calls,
  // additions to RMA, and a door into this computer are three subjects.
  const together = {
    startup: ['startup', 'window'],
    notifications: ['notify', 'sounds', 'notify-quiet'],
    projects: ['confirmations', 'native-history', 'archived'],
    browser: ['browser', 'browser-data'],
    support: ['this-install', 'diagnostics'],
  }
  for (const group of SETTING_GROUPS) {
    const own = SECTIONS.filter((section) => section.group === group.id)
    assert.ok(group.rail, `${group.label} has a heading`)
    if (together[group.id]) {
      assert.deepEqual(own.map(({ id }) => id), together[group.id], group.label)
      assert.equal(new Set(own.map(({ label }) => label)).size, own.length, 'each part has a title of its own')
    } else {
      assert.equal(own.length, 1, `${group.label} holds ${own.map(({ label }) => label).join(' and ')}`)
      assert.equal(own[0].label, group.label, 'the tab and its page share a name')
    }
  }
})

test('what RMA adds to chats is found by the words for it, on the desktop alone', () => {
  for (const [query, key] of [
    ['context', 'context'],
    ['ssh', 'context-add-servers'],
    ['add servers', 'context-add-servers'],
    ['plugin instructions', 'context-plugin-instructions'],
    ['open tab notes', 'context-tab-notes'],
  ]) {
    const found = searchSettings(query, SETTINGS_ENTRIES)
    assert.equal(found[0].section, 'context', query)
    assert.ok(key === 'context' || found[0].key === key, query)
  }
  assert.ok(searchSettings('open tabs', SETTINGS_ENTRIES).some((entry) => entry.key === 'context-tab-notes'))
  assert.ok(searchSettings('servers', SETTINGS_ENTRIES).some((entry) => entry.key === 'context-add-servers'))
  for (const where of [visibleSections(true), visibleSections(false, { web: true })]) {
    assert.ok(!where.some(({ id }) => id === 'context'))
  }
})

test('misplaced settings now live in their dedicated tabs', () => {
  assert.equal(SECTIONS.find((s) => s.id === 'sidebar')?.group, 'sidebar')
  assert.equal(SETTINGS_ENTRIES.find((e) => e.key === 'appearance-sidebar-search')?.section, 'sidebar')
  assert.equal(SETTINGS_ENTRIES.find((e) => e.key === 'appearance-sidebar-tools')?.section, 'sidebar')
  assert.equal(SECTIONS.find((s) => s.id === 'machine-mcp')?.group, 'machine-mcp')
  assert.equal(SECTIONS.find((s) => s.id === 'focus')?.group, 'focus')
  assert.equal(SETTINGS_ENTRIES.find((e) => e.key === 'startup-tray')?.section, 'window')
  assert.equal(SETTINGS_ENTRIES.find((e) => e.key === 'startup-above')?.section, 'window')
  assert.equal(SETTINGS_ENTRIES.find((e) => e.key === 'voice-servers')?.section, 'models')
  assert.equal(SETTINGS_ENTRIES.find((e) => e.key === 'recap-history')?.view, 'metrics')
  assert.equal(SETTINGS_ENTRIES.find((e) => e.key === 'integration-mode-selector')?.section, 'harnesses')
  assert.equal(SECTIONS.find((s) => s.id === 'island')?.group, 'island')
  assert.equal(SETTINGS_ENTRIES.find((e) => e.key === 'sign-in-pages')?.section, 'harnesses')
  assert.equal(SETTINGS_ENTRIES.find((e) => e.key === 'install-first-run')?.section, 'this-install')
  assert.equal(SETTINGS_ENTRIES.find((e) => e.key === 'browser-history')?.section, 'browser-data')
})

test('previous category names still find their settings', () => {
  for (const [query, section] of [
    ['Chats & projects', 'confirmations'],
    ['App preferences', 'appearance'],
    ['General', 'appearance'],
    ['Coding Apps', 'harnesses'],
    ['Cloud account', 'cloud'],
    ['Apps & integrations', 'harnesses'],
    ['Account & devices', 'cloud'],
    ['About & support', 'this-install'],
    ['Window & startup', 'startup'],
    ['Focus & recap', 'focus'],
    ['Focus', 'focus'],
    ['Projects', 'confirmations'],
    ['Archived chats', 'archived'],
    ['Chats outside RMA', 'native-history'],
    ['Week in review', 'metrics'],
    ['Integration mode', 'harnesses'],
    ['Ultra', 'harnesses'],
    ['Agent delegation', 'agents'],
    ['Voice', 'models'],
    ['Browsing & privacy', 'browser'],
    ['Data & downloads', 'browser-data'],
    ['Machine MCP', 'machine-mcp'],
    ['Diagnostics', 'diagnostics'],
    ['Sounds', 'sounds'],
    ['Quiet hours', 'notify-quiet'],
    ['Start with', 'startup'],
    ['Custom ACP', 'harnesses'],
  ]) {
    assert.equal(searchSettings(query)[0]?.section, section, query)
  }
})

// ---- the rows whose list is daemon data ----

const HARNESSES = [
  { id: 'claude', available: true, custom_endpoint_supported: true },
  { id: 'codex', available: true, custom_endpoint_supported: false },
  { id: 'grok', available: false, custom_endpoint_supported: false },
]
const MCP = [{ id: 'p1', name: 'files' }]
const ARCHIVED = [{ id: 's1', harness: 'claude' }]
const CHATS = { s1: { title: 'Nightly review' } }

const withData = (over = {}) => [
  ...SETTINGS_ENTRIES,
  ...dynamicEntries({ harnesses: HARNESSES, mcpServers: MCP, archived: ARCHIVED, chats: CHATS, ...over }),
]

test('the dynamic rows are built from the lists the view draws, not a name list', () => {
  const base = withData()
  // A seventh harness is searchable the moment it exists, with no edit here.
  const seventh = [...HARNESSES, { id: 'agy', available: true, custom_endpoint_supported: false }]
  const grown = withData({ harnesses: seventh })
  assert.equal(grown.length, base.length + 1)
  assert.equal(searchSettings('agy', grown)[0]?.key, 'harness-agy')
  assert.equal(
    searchSettings('agy', base).some((e) => e.key === 'harness-agy'),
    false,
    'and it is not there before it exists',
  )
  // One row per archived chat, so a chat's own title finds it.
  assert.equal(searchSettings('nightly', base)[0]?.key, 'archived-s1')
  // The archived actions exist only while something is archived. The pin is
  // the archived section's own rows: another section's prose can fuzzy-match
  // the same letters, and that is not an archived row answering.
  const archivedRowsFor = (q, over) =>
    searchSettings(q, withData(over)).filter((e) => e.section === 'archived')
  assert.ok(archivedRowsFor('restore an archived chat', {}).length > 0)
  assert.deepEqual(archivedRowsFor('restore an archived chat', { archived: [] }), [])
  // No data, no dynamic rows at all.
  assert.deepEqual(dynamicEntries({}), [])
})

test('the words a person types find the control, in the right order', () => {
  const index = withData()
  // A harness, by its name and by the verb a newcomer uses.
  assert.equal(searchSettings('claude', index)[0].key, 'harness-claude')
  assert.equal(searchSettings('install claude', index)[0].key, 'harness-claude')
  assert.equal(searchSettings('install codex', index)[0].key, 'harness-codex')
  // Destructive actions before a fuzzy detail line.
  assert.equal(searchSettings('delete', index)[0].key, 'archived-delete-action')
  assert.equal(searchSettings('unarchive', index)[0].key, 'archived-restore-action')
  // The projects row answers the verb as well as the noun.
  assert.equal(searchSettings('remove project', index)[0].key, 'new-tasks-projects')
  assert.equal(searchSettings('unregister', index)[0].key, 'new-tasks-projects')
  // The keyboard bar's one button.
  assert.equal(searchSettings('reset', index)[0].key, 'keyboard-reset')
  assert.equal(searchSettings('reset every shortcut', index)[0].key, 'keyboard-reset')
  // A key belongs to a source, and Models is where one is replaced.
  assert.ok(searchSettings('api key', index).some((e) => e.key === 'models-manage'))
  assert.equal(searchSettings('ollama', index)[0].key, 'models-connect')
  // Voice models are for plugins, and sit under the Apps' own.
  assert.equal(searchSettings('speech to text', index)[0].key, 'voice-servers')
})

test('every query that should find nothing still finds nothing', () => {
  const index = withData()
  assert.deepEqual(searchSettings('zzzxq', index), [])
  assert.deepEqual(searchSettings('zzz qqq', index), [])
  // A word no row carries, even split into words that exist: "key" alone matches,
  // but "key zzzxq" must not, because every word has to match the same row.
  assert.equal(searchSettings('key zzzxq', index).length, 0)
  // Restored is not archived: no archived row answers when the list is empty.
  assert.equal(
    searchSettings('nightly', withData({ archived: [] })).filter((e) => e.section === 'archived').length,
    0,
  )
})

test('no row is indexed twice, with or without data', () => {
  for (const index of [withData(), SETTINGS_ENTRIES]) {
    const keys = index.map((e) => e.key)
    assert.equal(new Set(keys).size, keys.length, 'entry keys are unique')
  }
  const sections = new Set(SECTIONS.map((s) => s.id))
  for (const entry of withData()) {
    assert.ok(sections.has(entry.section) || entry.view, `${entry.key} points at ${entry.section}`)
  }
})
// ---- model sources by the name their person gave them ----

const CONNECTIONS = [
  { id: 'e1', kind: 'server', name: 'My gateway', base_url: 'https://gateway.internal:8080/v1', enabled: true },
  { id: 'e2', kind: 'server', name: 'Home box', base_url: '192.168.1.9:4000', enabled: false },
  { id: 'c1', kind: 'chatgpt', name: 'ChatGPT', account_label: 'you@example.com', enabled: true },
]

test('a model source is findable by its name, its host and its account', () => {
  const index = withData({ connections: CONNECTIONS })
  assert.equal(searchSettings('my gateway', index)[0].key, 'connection-e1')
  assert.equal(searchSettings('gateway.internal', index)[0].key, 'connection-e1', 'by its host')
  assert.equal(searchSettings('192.168.1.9', index)[0].key, 'connection-e2', 'a bare address too')
  assert.equal(searchSettings('you@example.com', index)[0].key, 'connection-c1')
  assert.match(index.find((e) => e.key === 'connection-e2').detail, /Off/)
})

test('a renamed source is findable by the new name and not the old', () => {
  const index = withData({ connections: [{ ...CONNECTIONS[0], name: 'Work gateway' }] })
  assert.equal(searchSettings('work gateway', index)[0].key, 'connection-e1')
  assert.equal(searchSettings('my gateway', index).some((e) => e.key === 'connection-e1'), false)
})

test('with no sources only the section and its own rows are indexed', () => {
  for (const connections of [undefined, null, []]) {
    const rows = withData({ connections }).filter((e) => e.section === 'models')
    assert.deepEqual(rows.map((e) => e.key).sort(), ['models', 'models-connect', 'models-manage', 'voice-servers'])
  }
})

test('a host is read out of a base URL without trusting its shape', () => {
  assert.equal(hostOf('https://gateway.internal:8080/v1'), 'gateway.internal:8080')
  assert.equal(hostOf('gateway.internal/v1'), 'gateway.internal', 'no scheme still reads')
  assert.equal(hostOf('  '), '')
  assert.equal(hostOf('not a url at all'), 'not a url at all'.split('/')[0])
  assert.equal(hostOf(null), '')
})

test('Enter opens the first row, and nothing at all when there is no row', () => {
  // The search field's Enter goes through this rule, not its own copy of
  // "the first one": the rows and the keystroke must not be able to disagree.
  const rows = [
    { key: 'startup-reopen', label: 'Reopen', section: 'startup' },
    { key: 'appearance-motion', label: 'Motion', section: 'appearance' },
  ]
  assert.equal(resultToOpen(rows), rows[0])
  assert.equal(resultToOpen(rows, null), rows[0], 'no highlight is the first row')
  assert.equal(resultToOpen([rows[0]]), rows[0], 'one row is that row')
  // A highlight, when a list grows one, wins - and a highlight naming a row
  // that is no longer shown (the query changed) falls back to the first.
  assert.equal(resultToOpen(rows, 'appearance-motion'), rows[1])
  assert.equal(resultToOpen(rows, 'gone-row'), rows[0])
  // Nothing to open: Enter must do nothing, not act on the last answer.
  assert.equal(resultToOpen([]), null)
  assert.equal(resultToOpen(undefined), null)
  assert.equal(resultToOpen(null), null)
  assert.equal(resultToOpen('not a list'), null)
})

test('asking before a chat moves is found by the words a person would use', () => {
  const section = SECTIONS.find((s) => s.id === 'confirmations')
  assert.equal(section.label, 'Projects')
  assert.equal(section.group, 'projects')
  assert.equal(section.phone, true, 'the phone moves chats too')
  for (const q of ['move', 'confirm', "don't show", 'project']) {
    assert.ok(
      searchSettings(q).some((e) => e.key === 'confirmations-move'),
      `"${q}" finds the move confirm`,
    )
  }
})

test('words that name a row put it first, and folded worker options lead to their tab', () => {
  assert.equal(searchSettings('auto fold')[0].key, 'island-auto-fold')
  assert.equal(searchSettings('quiet from')[0].key, 'notify-quiet-from')
  assert.equal(searchSettings('team limits')[0].key, 'agents')
})

test('project folders and move confirmations resolve to the same section', () => {
  // A row filed among another tab's rows is one the next reader misses.
  const together = (section) => {
    const at = SETTINGS_ENTRIES.map((e, i) => (e.section === section && e.key !== section ? i : -1)).filter((i) => i >= 0)
    return at.length > 0 && at.at(-1) - at[0] === at.length - 1
  }
  assert.ok(together('appearance'), 'the Appearance rows are one run')
  assert.ok(together('confirmations'), 'the Projects rows are one run')
  assert.equal(searchSettings('remove project')[0].section, 'confirmations')
  assert.equal(searchSettings('ask before moving a chat')[0].section, 'confirmations')
  assert.equal(settingLocation('confirmations'), 'Chats & projects / Projects')
})

test('an old address of Settings or Account names a window over the app', () => {
  for (const name of ['settings', 'account', 'metrics', 'mobile']) assert.equal(opensPopup(name), true, name)
  for (const name of ['new', 'board', 'bots', '', 'some-chat-id']) assert.equal(opensPopup(name), false, name)
})
