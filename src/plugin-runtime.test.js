// The JavaScript plugin runtime's rules: what a record contributes, which
// calls a plugin's powers answer, which messages count as a frame's own, the
// page and policy a frame boots from, and where words land in a composer.

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import {
  ALL_CALLS,
  heldVersion,
  inputBusy,
  CHAT_CALLS,
  FRAME_SANDBOX,
  contributionsOf,
  frameAllow,
  frameCsp,
  frameDocument,
  frameOf,
  iconName,
  insertAt,
  insidePath,
  isPluginView,
  parseInput,
  parseViewKey,
  pluginStanding,
  readActions,
  readSettings,
  readStatus,
  refusal,
  ridesProject,
  settingsKey,
  shownNow,
  viewKey,
  withDefaults,
  PAGE_RUNTIMES,
} from './plugin-runtime.js'

const record = (over = {}) => ({
  id: 'board@local',
  name: 'board',
  runtime: 'js',
  scope: 'machine',
  enabled: true,
  powers: [],
  entry: 'main.js',
  contributes: {
    composer_inputs: [{ id: 'say', label: 'Say', icon: 'Microphone' }],
    views: [
      { id: 'board', title: 'Board', place: 'sidebar', entry: 'ui/board.html', icon: 'chart-bar' },
      { id: 'hosts', title: 'Hosts', place: 'machines', entry: 'ui/hosts.html' },
    ],
    settings: [
      { key: 'base_url', type: 'string', label: 'Address', default: 'https://api.example.com/v1' },
      { key: 'api_key', type: 'secret', label: 'Key' },
    ],
  },
  ...over,
})

test('a plugin frame is sandboxed to scripts and nothing else', () => {
  assert.equal(FRAME_SANDBOX, 'allow-scripts')
  assert.doesNotMatch(FRAME_SANDBOX, /same-origin|forms|popups|top-navigation|modals|downloads/)
})

test('what a plugin adds is read from its install record', () => {
  const ui = contributionsOf(record())
  assert.equal(ui.entry, 'main.js')
  assert.deepEqual(ui.inputs, [{ id: 'say', label: 'Say', icon: 'microphone', entry: 'main.js' }])
  // Only the sidebar's views are panes here; a view of another place is not
  // drawn as one.
  assert.deepEqual(
    ui.views.map((v) => [v.id, v.entry, v.icon]),
    [['board', 'ui/board.html', 'chartbar']],
  )
  assert.deepEqual(
    ui.settings.map((s) => [s.key, s.type]),
    [
      ['base_url', 'string'],
      ['api_key', 'secret'],
    ],
  )
  // A button with no page to run is never drawn.
  assert.deepEqual(contributionsOf(record({ entry: undefined })).inputs, [])
  // A page that climbs out of the folder is no page.
  assert.equal(contributionsOf(record({ entry: '../outside.js' })).entry, null)
  assert.deepEqual(contributionsOf({}), { entry: null, inputs: [], views: [], settings: [], actions: [], setUp: false })
})

test('an icon is one of the console\'s own, else the plugin piece', () => {
  assert.equal(iconName('Microphone'), 'microphone')
  assert.equal(iconName('magic-wand'), 'magicwand')
  assert.equal(iconName('MagicWand'), 'magicwand')
  assert.equal(iconName('ShieldCheck'), 'puzzlepiece')
  assert.equal(iconName(null), 'puzzlepiece')
})

test('a path is inside the plugin only when it never climbs out', () => {
  for (const good of ['main.js', 'ui/view.html', 'a/b/c.png']) assert.ok(insidePath(good), good)
  for (const bad of ['', '/etc/passwd', '../x', 'a/../../x', 'C:/x', 'a\\b', 'a//b', './a', null, 42]) {
    assert.equal(insidePath(bad), false, String(bad))
  }
})

test('the calls are a closed list, each gated by the power the record holds', () => {
  const none = { name: 'Board', powers: [], inputs: [] }
  // Not on the list: refused whatever the plugin was given.
  const every = { name: 'Board', powers: ['read_chats', 'agent_tools', 'network', 'microphone', 'run_programs'], inputs: [{ id: 'x' }] }
  for (const call of ['sessions.create', 'plugins.remove', 'settings.set', 'eval', '__proto__', 'constructor', 'toString', '', undefined]) {
    assert.match(refusal(call, every) ?? '', /no openremote call/, String(call))
  }
  // On the list: each power from the record.
  for (const [call, power] of [
    ['chats.list', 'read_chats'],
    ['chats.read', 'read_chats'],
    ['chats.start', 'agent_tools'],
    ['chats.steer', 'agent_tools'],
    ['chats.stop', 'agent_tools'],
    ['fetch', 'network'],
  ]) {
    assert.match(refusal(call, none), /not approved/, call)
    assert.equal(refusal(call, { ...none, powers: [power] }), null, call)
  }
  // The composer only for a plugin that adds a composer button.
  assert.match(refusal('composer.insert', none), /adds nothing to the composer/)
  assert.equal(refusal('composer.insert', { ...none, inputs: [{ id: 'say' }] }), null)
  // A plugin's own things need no power.
  for (const call of ['settings.get', 'files.read', 'ui.toast', 'ui.openView', 'ui.openSettings']) {
    assert.equal(refusal(call, none), null, call)
  }
  // The chat calls reach exactly the daemon's five methods.
  assert.deepEqual(Object.values(CHAT_CALLS).sort(), ['chats/list', 'chats/prompt', 'chats/read', 'chats/start', 'chats/stop'])
  assert.equal(ALL_CALLS.size, 15)
})

test("a process plugin's pages ask its program, and reach chats and the network only through it", () => {
  const proc = { name: 'Worktrunk', powers: ['agent_tools', 'run_programs', 'network', 'read_chats'], inputs: [{ id: 'w' }], runtime: 'process' }
  assert.equal(refusal('program.request', proc), null)
  // A JavaScript plugin has no program to ask.
  assert.match(refusal('program.request', { ...proc, runtime: 'js' }), /no program/)
  assert.match(refusal('program.request', { name: 'X', powers: [], inputs: [] }), /no program/)
  // Its powers are its program's, gated by the daemon there; the frame's
  // own chat and network routes stay a JavaScript plugin's.
  for (const call of ['chats.list', 'chats.start', 'fetch']) assert.match(refusal(call, proc), /through its own program/, call)
  for (const call of ['settings.get', 'files.read', 'ui.openView', 'composer.insert']) assert.equal(refusal(call, proc), null, call)
  assert.ok(PAGE_RUNTIMES.has('js') && PAGE_RUNTIMES.has('process') && !PAGE_RUNTIMES.has('wasm'))
})

test("a process plugin's entry is its program, never a page", () => {
  const plugin = record({ runtime: 'process', entry: 'bin/worktrunk', contributes: {
    composer_inputs: [{ id: 'worktrees', label: 'Worktrees', icon: 'code', entry: 'ui/composer.js' }, { id: 'pageless', label: 'No page' }],
    views: [{ id: 'main', title: 'Worktrees', place: 'sidebar', entry: 'ui/view.html' }],
  } })
  const ui = contributionsOf(plugin)
  assert.equal(ui.entry, null)
  assert.deepEqual(ui.inputs.map((i) => [i.id, i.entry]), [['worktrees', 'ui/composer.js']])
  assert.deepEqual(ui.views.map((v) => v.entry), ['ui/view.html'])
})

test('a message counts only from a frame the host made, with the opaque origin', () => {
  const win = { name: 'frame window' }
  const frame = { win, pluginId: 'board@local' }
  const frames = new Map([[win, frame]])
  const ok = { source: win, origin: 'null', data: { openremote: 1, kind: 'call', id: 1, method: 'ui.toast' } }
  assert.equal(frameOf(ok, frames), frame)
  // Another window, even with the right shape and origin.
  assert.equal(frameOf({ ...ok, source: { name: 'another' } }, frames), null)
  assert.equal(frameOf({ ...ok, source: null }, frames), null)
  // The right window with an origin of its own: it is no longer sandboxed
  // as it was made, so it is not answered.
  for (const origin of ['http://tauri.localhost', 'https://evil.example', '', undefined, 'null ']) {
    assert.equal(frameOf({ ...ok, origin }, frames), null, String(origin))
  }
  // The bridge's own shape only.
  for (const data of [
    null,
    'call',
    { kind: 'call', id: 1, method: 'x' },
    { openremote: 2, kind: 'call', id: 1, method: 'x' },
    { openremote: 1, kind: 'reply', id: 1 },
    { openremote: 1, kind: 'call', id: '1', method: 'x' },
    { openremote: 1, kind: 'call', id: 1 },
  ]) {
    assert.equal(frameOf({ ...ok, data }, frames), null, JSON.stringify(data))
  }
  assert.equal(frameOf(ok, null), null)
})

test("a frame's page names the console's origin and its bridge, never the token or the daemon", () => {
  const page = frameDocument('http://tauri.localhost')
  assert.match(page, /<script src="http:\/\/tauri\.localhost\/plugin-bridge\.js"><\/script>/)
  const webPage = frameDocument('https://rma.moreweb.space', '/app/')
  assert.match(webPage, /<script src="https:\/\/rma\.moreweb\.space\/app\/plugin-bridge\.js"><\/script>/)
  assert.doesNotMatch(page, /token|Bearer|Authorization|127\.0\.0\.1|localStorage/i)
  // The frame's own policy: nothing of its own to reach, scripts only from
  // the console's bridge and what it makes inside itself.
  const policy = Object.fromEntries(
    frameCsp('http://tauri.localhost')
      .split(';')
      .map((d) => d.trim().split(/\s+/))
      .map(([name, ...sources]) => [name, sources]),
  )
  assert.deepEqual(policy['default-src'], ["'none'"])
  assert.deepEqual(policy['connect-src'], ["'none'"])
  assert.deepEqual(policy['frame-src'], ["'none'"])
  assert.deepEqual(policy['form-action'], ["'none'"])
  assert.deepEqual(policy['script-src'], ['http://tauri.localhost', 'blob:'])
  assert.ok(!Object.values(policy).flat().some((s) => s === '*' || /^https?:\/\/(?!tauri\.localhost$)/.test(s)))
  // The origin is written as text, never as markup.
  assert.doesNotMatch(frameDocument('x"><script>alert(1)</script>'), /"><script>alert/)
})

test('the microphone is delegated only to a plugin given it', () => {
  assert.equal(frameAllow([]), undefined)
  assert.equal(frameAllow(['network']), undefined)
  assert.equal(frameAllow(['microphone']), 'microphone *')
  assert.equal(frameAllow(undefined), undefined)
})

test("a project's plugin is for its project's chats only", () => {
  assert.equal(ridesProject({ scope: 'machine' }, null), true)
  assert.equal(ridesProject({ scope: 'global' }, 'p1'), true)
  for (const scope of ['project', 'project_local']) {
    assert.equal(ridesProject({ scope, project: 'p1' }, 'p1'), true)
    assert.equal(ridesProject({ scope, project: 'p1' }, 'p2'), false)
    assert.equal(ridesProject({ scope, project: 'p1' }, null), false)
    assert.equal(ridesProject({ scope, project: null }, null), false, 'a malformed record rides nothing')
  }
})

test('a view key round-trips, ids with a project included', () => {
  const id = 'board@local~6c1f'
  assert.equal(viewKey(id, 'main'), 'plugin:board@local~6c1f/main')
  assert.deepEqual(parseViewKey(viewKey(id, 'main')), { pluginId: id, viewId: 'main' })
  assert.equal(isPluginView('plugin:x/y'), true)
  assert.equal(isPluginView('new'), false)
  assert.equal(parseViewKey('plugin:/y'), null)
  assert.equal(parseViewKey('plugin:x/'), null)
  assert.equal(settingsKey('board@local~6c1f'), 'plugin-board-local-6c1f')
})

test('a plugin reads every setting it declares and never a secret', () => {
  const { settings } = contributionsOf(record())
  const read = withDefaults({ values: {}, secrets: { api_key: 'set' }, api_key: 'sk-leak' }, settings)
  assert.deepEqual(read, { values: { base_url: 'https://api.example.com/v1' }, secrets: { api_key: 'set' } })
  // A secret value the answer somehow carried stays out.
  const odd = withDefaults({ values: { api_key: 'sk-leak' }, secrets: { api_key: 'sk-leak' } }, settings)
  assert.equal(JSON.stringify(odd).includes('sk-leak'), false)
  assert.deepEqual(withDefaults(null, settings).secrets, { api_key: 'unset' })
})

test('a field means its setting', () => {
  const number = { key: 'n', type: 'number', label: 'N', min: 1, max: 30 }
  assert.deepEqual(parseInput(number, '5'), { value: 5 })
  assert.deepEqual(parseInput(number, ''), { value: null })
  assert.match(parseInput(number, '0').error, /at least 1/)
  assert.match(parseInput(number, 'x').error, /takes a number/)
  const choice = { key: 'c', type: 'enum', label: 'C', options: [{ value: 'a', label: 'A' }] }
  assert.deepEqual(parseInput(choice, 'a'), { value: 'a' })
  assert.match(parseInput(choice, 'b').error, /not one of/)
})

test('words go in at the cursor with a space where they would touch', () => {
  assert.deepEqual(insertAt('hello', 5, 5, 'world'), { text: 'hello world', caret: 11 })
  assert.deepEqual(insertAt('hello there', 6, 6, 'big'), { text: 'hello big there', caret: 10 })
  assert.deepEqual(insertAt('', 0, 0, 'hi'), { text: 'hi', caret: 2 })
  assert.deepEqual(insertAt('a  b', 2, 2, 'x'), { text: 'a x b', caret: 3 })
  assert.deepEqual(insertAt('replace me', 0, 7, 'keep'), { text: 'keep me', caret: 4 })
})

test("a plugin view passes up only the app's moving-around keys, by name, and only while focused", async () => {
  const { PLUGIN_KEY_ACTIONS, keyPassesUp } = await import('./plugin-runtime.js')
  const { CATALOG } = await import('./shortcuts.js')
  const { FEATURES } = await import('./features/views.js')
  // The list itself, so a change to it is a change someone made on purpose.
  // Feature views' own keys (src/features/<id>/) join it as navigation.
  assert.deepEqual([...PLUGIN_KEY_ACTIONS].sort(), [
    ...FEATURES.actions.map(({ id }) => id),
    'cheat-sheet',
    'first-chat',
    'focus-pane-1',
    'focus-pane-2',
    'focus-pane-3',
    'focus-pane-4',
    'last-chat',
    'new-chat',
    'next-chat',
    'palette',
    'prev-chat',
    'search-chats',
    'toggle-sidebar',
    'view-account',
    'view-automations',
    'view-machines',
    'view-metrics',
    'view-mobile',
    'view-plugins',
    'view-settings',
  ].sort())
  // Every name is a real action, and every action that passes is on it.
  const ids = new Set(CATALOG.map((a) => a.id))
  for (const id of PLUGIN_KEY_ACTIONS) assert.ok(ids.has(id), id)
  const focusedView = { view: true, focused: true }
  const passing = CATALOG.filter((a) => keyPassesUp(a, focusedView)).map((a) => a.id).sort()
  assert.deepEqual(passing, [...PLUGIN_KEY_ACTIONS].sort())
  // Fails closed: an action the list doesn't name, even in a group the
  // others belong to, does not pass.
  assert.equal(keyPassesUp({ id: 'something-new', group: 'navigation' }, focusedView), false)
  for (const id of ['steer', 'stop', 'archive', 'interrupt', 'close-pane', 'toggle-mode', 'pick-permission', 'browser-close-tab']) {
    assert.equal(keyPassesUp(CATALOG.find((a) => a.id === id), focusedView), false, id)
  }
  assert.equal(keyPassesUp(CATALOG.find((a) => a.id === 'new-chat'), { view: false, focused: true }), false)
  assert.equal(keyPassesUp(CATALOG.find((a) => a.id === 'new-chat'), { view: true, focused: false }), false)
  assert.equal(keyPassesUp(undefined, focusedView), false)
})

test("a project's plugin view shows only where it was opened from its project", async () => {
  const { viewShown } = await import('./plugin-runtime.js')
  assert.equal(viewShown({ scope: 'machine' }, undefined), true)
  assert.equal(viewShown({ scope: 'global' }, 'p2'), true)
  for (const scope of ['project', 'project_local']) {
    const plugin = { scope, project: 'p1' }
    assert.equal(viewShown(plugin, 'p1'), true)
    assert.equal(viewShown(plugin, undefined), false, 'a stale hash or history entry: never opened here')
    assert.equal(viewShown(plugin, null), false)
    assert.equal(viewShown(plugin, 'p2'), false)
  }
})

test("a plugin's initial marks its button", async () => {
  const { pluginInitial } = await import('./plugin-runtime.js')
  assert.equal(pluginInitial('Dictation'), 'D')
  assert.equal(pluginInitial('  voice notes'), 'V')
  assert.equal(pluginInitial('élan'), 'É')
  assert.equal(pluginInitial(''), '?')
})

test("a text field holds only the user's own value; the default is its placeholder", async () => {
  const { fieldPlaceholder, typedValue } = await import('./plugin-runtime.js')
  const address = { key: 'base_url', type: 'string', default: 'https://api.openai.com/v1', placeholder: 'An address' }
  assert.equal(typedValue(address, 'https://api.openai.com/v1'), '')
  assert.equal(typedValue(address, null), '')
  assert.equal(typedValue(address, 'http://127.0.0.1:9000/v1'), 'http://127.0.0.1:9000/v1')
  assert.equal(fieldPlaceholder(address), 'https://api.openai.com/v1')
  assert.equal(fieldPlaceholder({ ...address, default: '' }), 'An address')
  assert.equal(fieldPlaceholder({ key: 'x', default: null }), '')
  const minutes = { key: 'max', type: 'number', default: 10 }
  assert.equal(typedValue(minutes, 10), '')
  assert.equal(typedValue(minutes, 12), '12')
})

test('"Use default" saves the default by a click, and a saved default shows as saved', async () => {
  const { offersDefault, typedValue } = await import('./plugin-runtime.js')
  const address = { key: 'base_url', type: 'string', default: 'https://api.openai.com/v1' }
  // Not saved: the field is empty (the default is its placeholder) and the
  // default is offered, since only a saved address is the user's word.
  assert.equal(typedValue(address, 'https://api.openai.com/v1', false), '')
  assert.equal(offersDefault(address, 'https://api.openai.com/v1', false), true)
  // Saved by "Use default": the field shows it, and it is not offered again.
  assert.equal(typedValue(address, 'https://api.openai.com/v1', true), 'https://api.openai.com/v1')
  assert.equal(offersDefault(address, 'https://api.openai.com/v1', true), false)
  // Something else saved: the default is offered again.
  assert.equal(offersDefault(address, 'http://127.0.0.1:9000/v1', true), true)
  // No default, or an empty one: nothing to offer.
  assert.equal(offersDefault({ key: 'x', default: null }, null, false), false)
  assert.equal(offersDefault({ key: 'x', default: '' }, null, false), false)
})

test('the front project: a plugin view is its own plugin\'s, a chat is its folder\'s, anything else none', async () => {
  const { frontProject, viewKey } = await import('./plugin-runtime.js')
  const projects = [{ id: 'p1', folders: ['C:/a'] }, { id: 'p2', folders: ['C:/b'] }]
  const sessions = [{ id: 'c1', workspace: 'C:/a' }, { id: 'c2', workspace: 'C:/elsewhere' }]
  const key = viewKey('tool@p2', 'main')
  const viewInfo = (k) => (k === key ? { plugin: { project: 'p2' } } : null)
  assert.equal(frontProject('c1', { sessions, projects, viewInfo }), 'p1')
  assert.equal(frontProject('c2', { sessions, projects, viewInfo }), null, 'a chat in no project')
  assert.equal(frontProject(key, { sessions, projects, viewInfo }), 'p2')
  assert.equal(frontProject(viewKey('global@x', 'v'), { sessions, projects, viewInfo }), null)
  assert.equal(frontProject(null, { sessions, projects, viewInfo }), null)
  assert.equal(frontProject('settings'), null)
})

test('multi-button composer inputs resolve distinct entry pages and deduplicate shared ones', async () => {
  const { backgroundEntries, backgroundKey, contributionsOf, inputPage } = await import('./plugin-runtime.js')
  const ui = contributionsOf({
    runtime: 'process',
    contributes: {
      composer_inputs: [
        { id: 'one', label: 'One', icon: 'magic-wand', entry: 'ui/one.js' },
        { id: 'two', label: 'Two', icon: 'sparkle', entry: 'ui/two.js' },
        { id: 'three', label: 'Three', icon: 'code', entry: 'ui/one.js' },
      ],
    },
  })
  assert.equal(ui.inputs[0].icon, 'magicwand')
  assert.deepEqual(backgroundEntries(ui), ['ui/one.js', 'ui/two.js'])
  assert.equal(inputPage(ui, 'one'), 'ui/one.js')
  assert.equal(inputPage(ui, 'two'), 'ui/two.js')
  assert.equal(inputPage(ui, 'three'), 'ui/one.js')
  assert.notEqual(backgroundKey('p@local', 'ui/one.js'), backgroundKey('p@local', 'ui/two.js'))
})

test('a running plugin page is not replaced while its button is at work', () => {
  const held = new Map()
  assert.equal(heldVersion(held, 'p', 1, false), 1)
  // Updated while recording: the page that is recording stays.
  assert.equal(heldVersion(held, 'p', 2, true), 1)
  assert.equal(heldVersion(held, 'p', 2, false), 2)
  // Nothing was running before: the newest, busy or not.
  assert.equal(heldVersion(held, 'q', 2, true), 2)

  const states = { 'a@m/mic': { state: 'active' }, 'b@m/mic': { state: 'idle' } }
  assert.equal(inputBusy(states, 'a@m'), true)
  assert.equal(inputBusy(states, 'b@m'), false)
  assert.equal(inputBusy(states, 'a'), false)
})

test('an open plugin view swaps to the new version without going blank', () => {
  const read = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')
  const view = read('PluginView.jsx')
  // The view is one element across versions; the version is the frame's.
  assert.match(view, /<LivePluginFrame\s+key=\{`\$\{info\.plugin\.id\}\|\$\{info\.view\.id\}`\}\s+version=\{info\.plugin\.updated_at/)
  const host = read('plugins-host.jsx')
  // The old page stays up until the new one has drawn itself and the user
  // is not in it.
  assert.match(host, /export function LivePluginFrame/)
  assert.match(host, /frame\.onSettled\?\.\(\)/)
  assert.match(host, /document\.activeElement === /)
  assert.match(host, /heldVersion\(/)
})

test("a plugin's actions and start come from its record, and either gives it a place in Settings", () => {
  const ui = contributionsOf({ contributes: { start: 'boot', actions: [{ id: 'wipe', label: 'Wipe', confirm: 'Sure?', danger: true }, { label: 'no id' }] } })
  assert.deepEqual(ui.actions, [{ id: 'wipe', label: 'Wipe', help: null, confirm: 'Sure?', danger: true, show_when: null }])
  assert.equal(ui.setUp, true)
  assert.equal(contributionsOf({ contributes: { start: 'boot' } }).setUp, true)
  assert.deepEqual(readActions(null), [])
})

test('a conditional setting shows by the saved choice, else by the default', () => {
  const settings = readSettings([
    { key: 'server', type: 'enum', options: [{ value: 'local' }, { value: 'cloud' }], default: 'local' },
    { key: 'keep', type: 'boolean' },
    { key: 'url', type: 'string', show_when: { key: 'server', in: ['cloud'] } },
    { key: 'port', type: 'number', show_when: { key: 'keep', in: [true] } },
    { key: 'lost', type: 'string', show_when: { key: 'gone', in: ['x'] } },
  ])
  const shown = (values) => settings.filter((s) => shownNow(s, settings, values)).map((s) => s.key)
  assert.deepEqual(shown({}), ['server', 'keep'])
  assert.deepEqual(shown({ server: 'cloud', keep: true }), ['server', 'keep', 'url', 'port'])
  assert.deepEqual(shown({ server: null, keep: false }), ['server', 'keep'])
})

test('a status is read only in its own shape', () => {
  const full = readStatus({
    state: 'working', title: ' Installing ', detail: 'x'.repeat(400), progress: 1.5,
    link: { url: 'https://example.com/device', code: 'ABCD' }, actions: ['cancel', 7],
  })
  assert.equal(full.title, 'Installing')
  assert.equal(full.detail.length, 300)
  assert.equal(full.progress, 1)
  assert.deepEqual(full.link, { url: 'https://example.com/device', label: 'Open the page', code: 'ABCD' })
  assert.deepEqual(full.actions, ['cancel'])
  for (const url of ['http://example.com', 'javascript:alert(1)', 'file:///c:/x', 'nonsense', undefined]) {
    assert.equal(readStatus({ state: 'ready', title: 'Ready', link: { url } }).link, null, String(url))
  }
  assert.equal(readStatus({ state: 'ready', title: 'Ready', progress: '0.4' }).progress, null)
  for (const bad of [null, {}, { state: 'ready' }, { state: 'dancing', title: 'x' }]) assert.equal(readStatus(bad), null)
})

test("a plugin's standing is its program's word, else what is known", () => {
  const plugin = { enabled: true, contributes: {} }
  const status = { state: 'ready', title: 'Ready' }
  assert.equal(pluginStanding(plugin, { process: { state: 'running' }, status }).title, 'Ready')
  assert.equal(pluginStanding({ ...plugin, enabled: false }, { status }).title, 'Off')
  assert.equal(pluginStanding(plugin, { process: { state: 'running' }, status: null }).title, 'Running')
  assert.match(pluginStanding(plugin, { process: { state: 'waiting', error: 'exit 1' } }).detail, /\(exit 1\)/)
  assert.match(pluginStanding(plugin, null).detail, /when something needs it/)
  assert.match(pluginStanding({ ...plugin, contributes: { start: 'boot' } }, null).detail, /starts with RMA/)
})
