import test from 'node:test'
import assert from 'node:assert/strict'
import {
  canContinue, continueChat, madeSettings, mergeEvents, numberTurns, outsideApi, outsideChat, outsideNotice, outsideSettings, permissionNote, recordOf,
} from './outside-chat.js'

const row = { id: 'a'.repeat(32), app: 'codex', title: 'Fix the legend', cwd: 'C:/Tides', updated_at: 9 }
const user = (seq, text) => ({ seq, type: 'message.added', message: { id: `n-${seq}`, role: 'user', text } })
const agent = (seq, text) => ({ seq, type: 'message.added', message: { id: `n-${seq}`, role: 'assistant', text } })
const call = (seq, id) => ({ seq, type: 'tool.started', turn: 0, name: 'commandExecution', call_id: id, input: { command: 'ls' } })
const result = (seq, id) => ({ seq, type: 'tool.result', turn: 0, name: '', call_id: id, output: 'a.txt', is_error: false })
const end = (seq) => ({ seq, type: 'turn.completed', turn: 0, outcome: 'completed', coarse: 'completed' })
const settings = { model: 'gpt', effort: null, fast: false, permissionMode: null }

test('a log reads as an ordinary chat: words, steps with their results, compactions', () => {
  const chat = outsideChat(row, [
    user(1, 'List the files'), call(2, 'c1'), result(3, 'c1'), agent(4, 'One file.'), end(5),
    { seq: 6, type: 'note.added', text: 'This session was compacted before this message.' },
    user(7, 'Thanks'),
  ], settings)
  assert.equal(chat.id, 'native-' + row.id)
  assert.equal(chat.status, 'idle')
  assert.equal(chat.title, 'Fix the legend')
  const tool = chat.timeline.find((item) => item.kind === 'tool')
  assert.deepEqual([tool.name, tool.input.command, tool.result], ['commandExecution', 'ls', 'a.txt'])
  assert.deepEqual(chat.timeline.filter((item) => item.role === 'user').map((item) => item.text), ['List the files', 'Thanks'])
  assert.ok(chat.timeline.some((item) => /compacted/.test(item.text ?? '')))
})

test('turns are numbered over the pages, and a result finds its call on an older one', () => {
  const newest = [result(3, 'c1'), agent(4, 'Done'), end(5), user(6, 'More')]
  assert.equal(numberTurns(newest).some((event) => event.type === 'tool.result'), false, 'its call is not here yet')
  const whole = numberTurns(mergeEvents([user(1, 'Go'), call(2, 'c1')], newest))
  const found = whole.find((event) => event.type === 'tool.result')
  assert.deepEqual([found.name, found.turn], ['commandExecution', 0])
  assert.equal(whole.at(-1).message.turn, 1)
})

test('a page read twice shows once', () => {
  const events = [user(1, 'Go'), agent(2, 'Yes')]
  assert.deepEqual(mergeEvents(events, [agent(2, 'Yes'), user(3, 'On')]).map(({ seq }) => seq), [1, 2, 3])
  assert.equal(mergeEvents(events, []), events)
})

test('a message Search found is read from its record, unless it is here already', () => {
  const events = [{ seq: 1, type: 'message.added', message: { id: 'native-900-0', role: 'user', text: 'Go' } }]
  assert.equal(recordOf('native-120-1', events), '120')
  assert.equal(recordOf('native-120-1', null), '120')
  assert.equal(recordOf('native-900-0', events), null)
  assert.equal(recordOf(null, events), null)
  assert.equal(recordOf('m-1', events), null)
})

test('an unread chat is loading, and one with nothing to show is not', () => {
  assert.equal(outsideChat(row, null, settings).foldedSeq, null)
  assert.equal(outsideChat(row, [], settings).foldedSeq, 0)
})

test('it goes on with its own settings, then with what was used last on that App', () => {
  const app = { id: 'codex', permission_modes: [{ w: 'manual', means: 'manual' }, { w: 'accept_edits', means: 'accept_edits' }] }
  const start = { mode: 'last', last: { harness: 'codex', model: 'gpt-last', effort: 'high' } }
  const permission = () => 'manual'
  const own = outsideSettings(row, { model: 'gpt-own', permission_mode: 'accept_edits' }, app, { start, permission })
  assert.deepEqual(own, { model: 'gpt-own', effort: null, permissionMode: 'accept_edits', fast: false })
  assert.deepEqual(outsideSettings(row, {}, app, { start, permission }),
    { model: 'gpt-last', effort: 'high', permissionMode: 'manual', fast: false })
  const other = { mode: 'last', last: { harness: 'claude', model: 'opus' } }
  assert.equal(outsideSettings(row, {}, app, { start: other, permission }).model, null, 'never another App\'s model')
})

test('a permission is never guessed while the log has not said, and never grows', () => {
  const app = { id: 'codex', permission_modes: ['manual', 'accept_edits', 'bypass_permissions'].map((w) => ({ w, means: w })) }
  const last = { start: { mode: 'last', last: null }, permission: () => 'bypass_permissions' }
  const reading = outsideSettings(row, null, app, last)
  assert.equal(reading.permissionMode, null)
  assert.equal(permissionNote('reading', reading), 'Reading…')
  assert.equal(permissionNote('failed', reading), 'Choose permission')
  assert.equal(outsideSettings(row, {}, app, last).permissionMode, 'bypass_permissions', 'the log says none: the last choice')
  assert.equal(permissionNote('ready', { permissionMode: null }), null)
  assert.equal(outsideSettings(row, { permission_mode: 'plan' }, app, last).permissionMode, 'manual', 'the strictest it has')
  assert.equal(outsideSettings(row, { permission_mode: 'auto' }, app, last).permissionMode, 'accept_edits', 'the closest that allows no more')
  assert.equal(outsideSettings(row, { permission_mode: 'plan' }, null, last).permissionMode, 'plan', 'before the App is known')
  const unsure = outsideNotice(row, { open: 'no', folder: true }, { unsure: true })
  assert.match(unsure.words, /which permission/)
  assert.equal(unsure.action, 'again')
})

test('after a first try the box shows what the chat that was made has', () => {
  const made = madeSettings({ id: 's', model: 'gpt', permission_mode: 'plan' })
  assert.deepEqual(made, { model: 'gpt', effort: null, permissionMode: 'plan', fast: false })
})

test('open elsewhere is only said of what was found', () => {
  const state = { open: 'no', busy: false, folder: true }
  assert.equal(outsideNotice(row, null), null)
  assert.equal(outsideNotice(row, state), null)
  const busy = outsideNotice(row, { ...state, open: 'elsewhere', place: 'VS Code', busy: true })
  assert.match(busy.words, /^Open in VS Code and working\./)
  assert.equal(busy.action, 'copy')
  const unknown = outsideNotice(row, { ...state, open: 'unknown' })
  assert.ok(unknown.quiet && !unknown.action)
  assert.ok(canContinue(row, { ...state, open: 'unknown' }), 'not knowing stops nobody')
})

test('archived, conflicting and folderless chats say what to do and take no message', () => {
  const state = { open: 'no', folder: true }
  for (const [chat, now, words] of [
    [{ ...row, archived: true }, state, /Unarchive it there/],
    [{ ...row, conflict: true }, null, /Open it in Codex to choose one/],
    [row, { open: 'no', folder: false }, /folder .* is gone/],
  ]) {
    assert.match(outsideNotice(chat, now).words, words)
    assert.equal(outsideNotice(chat, now).action, 'again')
    assert.equal(canContinue(chat, now), false)
  }
})

test('reading asks the daemon for no RMA chat, and a change makes one first', async () => {
  const calls = []
  const api = { call: async (...args) => { calls.push(args); return {} }, blob: async () => 'own' }
  let made = 0
  const own = outsideApi(api, 'native-x', { native: 'x', adopt: async () => { made += 1; return { id: 'rma-1' } } })
  await assert.rejects(own.call('GET', '/sessions/native-x/tasks'), { status: 404 })
  assert.equal(made + calls.length, 0)
  await own.call('GET', '/approvals')
  await own.call('POST', '/sessions/native-x/settings', { fast: true })
  assert.equal(made, 1)
  assert.deepEqual(calls.map(([method, path]) => `${method} ${path}`), ['GET /approvals', 'POST /sessions/rma-1/settings'])
  assert.equal(await own.blob('abc'), 'own')
})

test('continuing names the settings and asks for a copy only when told to', async () => {
  const sent = []
  const api = { call: async (...args) => { sent.push(args) } }
  await continueChat(api, 'x', { ...settings, permissionMode: 'manual' }, { picked: { permissionMode: 'manual', model: 'gpt' } })
  await continueChat(api, 'x', settings, { copy: true })
  assert.deepEqual(sent.map(([, path, body]) => [path, body.copy]), [['/native-chats/x/continue', false], ['/native-chats/x/continue', true]])
  assert.equal(sent[0][2].permission_mode, 'manual')
  assert.deepEqual(sent.map(([, , body]) => body.picked), [['permission_mode', 'model'], []])
})
