import assert from 'node:assert/strict'
import test from 'node:test'
import { chatRights, folderName, metaItems, notices, statusLine } from './chat-header.js'

test('folder labels work for both path styles and keep roots meaningful', () => {
  assert.equal(folderName('C:\\dev\\OpenRemote\\'), 'OpenRemote')
  assert.equal(folderName('/home/me/OpenRemote/'), 'OpenRemote')
  assert.equal(folderName('C:\\'), 'C:\\')
  assert.equal(folderName('/'), '/')
  assert.equal(folderName(null), 'Home folder')
})

test('meta keeps the full folder and branch for hover, and lets idle stay quiet', () => {
  const items = metaItems({ workspace: 'C:/dev/OpenRemote', status: 'waiting' }, {
    app: 'Codex', device: 'Studio PC', gitPlace: { branch: 'main', title: 'Branch main' },
  })
  assert.deepEqual(items, [
    { kind: 'folder', label: 'OpenRemote', title: 'C:/dev/OpenRemote' },
    { kind: 'branch', label: 'main', title: 'Branch main' },
    { kind: 'app', label: 'Codex', device: 'Studio PC' },
    { kind: 'status', state: 'waiting', label: 'Needs your input' },
  ])
  assert.equal(statusLine('idle'), null)
  assert.equal(statusLine('working').label, 'Running')
})

test('meta names an added account last, and leaves the existing sign-in out', () => {
  const kinds = (options) => metaItems({ workspace: '/a', status: 'running' }, { app: 'Pi', ...options }).map(({ kind }) => kind)
  assert.deepEqual(kinds(), ['folder', 'app', 'status'])
  assert.deepEqual(kinds({ account: 'Work' }), ['folder', 'app', 'status', 'account'])
  const last = metaItems({ workspace: '/a', status: 'running' }, { app: 'Pi', device: 'gpu-box', away: true }).at(-1)
  assert.deepEqual(last, { kind: 'status', state: 'stopped', label: 'Offline' }, 'not still running')
  const shared = (hands) => metaItems({ workspace: '/a' }, { app: 'Pi', shared: { team_name: 'Atlas', hands } }).at(-1)
  assert.deepEqual([shared([]).label, shared(undefined).label], ['Atlas', 'Atlas'])
  assert.equal(shared([{ email: 'sam@x.dev' }]).label, 'sam@x.dev can reply')
  assert.match(shared([{ email: 'sam@x.dev' }]).title, /Everyone on Atlas can read it/)
})

test('a chat can be filed away where it is RMA\'s own to file', () => {
  const can = (chat, options) => {
    const { rename, move, archive, delete: remove, sync } = chatRights(chat, { access: 'here', cloudReady: true, canRename: true, ...options })
    return Object.entries({ rename, move, archive, remove, sync }).filter(([, yes]) => yes).map(([name]) => name)
  }
  assert.deepEqual(can({ id: 'a' }), ['rename', 'move', 'archive', 'remove', 'sync'])
  assert.deepEqual(can({ id: 'a', movedTo: { device: 'box', chat: 'b' } }), ['rename', 'remove'], 'one that goes on elsewhere is only read here')
  assert.deepEqual(can({ id: 'a', executor: 'elsewhere' }, { access: 'offline' }), ['rename', 'move', 'archive', 'remove'])
  // An App that writes titles is asked for one where the chat can be renamed.
  const newTitle = (chat, options) => chatRights(chat, { access: 'here', canRename: true, canNewTitle: true, ...options }).newTitle
  assert.equal(newTitle({ id: 'a' }), true)
  for (const without of [{ canNewTitle: null }, { canRename: null }, { paired: true }, { ofBot: true }]) {
    assert.equal(newTitle({ id: 'a' }, without), false, JSON.stringify(without))
  }
  assert.equal(newTitle({ id: `native-${'0'.repeat(32)}` }), false)
  assert.deepEqual(can({ id: 'a' }, { cloudReady: false }), ['rename', 'move', 'archive', 'remove'])
  assert.deepEqual(can({ id: 'a' }, { web: true, paired: true, canRename: false }), [])
  // Bots starts a fresh conversation instead of filing the old one away.
  assert.deepEqual(can({ id: 'a' }, { ofBot: true, canRename: false }), [])
  // The App keeps this one: RMA can only hide it here.
  assert.deepEqual(can({ id: `native-${'0'.repeat(32)}` }, { cloudReady: false, canRename: false }), ['archive'])
})

test('Move to Cloud is for private chats on the signed-in desktop, including App histories', () => {
  const offered = (chat, options) => chatRights(chat, { cloudReady: true, ...options }).sync
  assert.equal(offered({ id: 'local' }), true)
  assert.equal(offered({ id: `native-${'a'.repeat(32)}` }), true)
  assert.equal(offered({ id: 'synced', executor: 'this-device' }), false)
  for (const options of [{ web: true }, { paired: true }, { ofBot: true }, { cloudReady: false }]) {
    assert.equal(offered({ id: 'local' }, options), false)
  }
})

test('notices keep failed operations visible next to the machine action', () => {
  const rights = chatRights({ executor: 'another' }, { access: 'not-machine' })
  const rows = notices({ status: 'failed', lastError: 'Stopped unexpectedly' }, rights, {
    error: 'Try again',
  })
  assert.deepEqual(rows.map(({ kind }) => kind), ['error', 'failure', 'machine'])
  assert.equal(rows[0].text, 'Try again')
})

test('a failed chat reports the stop without painting the terminal log across the header', () => {
  const chat = { status: 'failed', lastError: 'harness process exited; its last words: \x1b[31mERROR\x1b[0m failed to refresh available models: request timed out' }
  assert.deepEqual(notices(chat, {})[0], {
    kind: 'failure',
    text: 'This chat stopped unexpectedly.',
    details: 'harness process exited\nERROR failed to refresh available models: request timed out',
  })
  assert.deepEqual(notices({ ...chat, lastError: null }, {})[0], {
    kind: 'failure', text: 'This chat stopped unexpectedly.', details: '',
  })
})

test('an App that could not start says why, in view', () => {
  const lastError = 'OpenCode could not start: it stopped with exit code 1.\n\x1b[31mError\x1b[0m: no disk space\nTry again'
  assert.deepEqual(notices({ status: 'failed', lastError, unstarted: true }, {}, { app: 'OpenCode' })[0], {
    kind: 'failure',
    text: 'OpenCode could not start: it stopped with exit code 1.',
    details: 'Error: no disk space\nTry again',
    open: true,
  })
  // Any other failure before the first message is a failed start as well.
  const missing = { status: 'failed', lastError: 'driver: spawn failed: No such file or directory', unstarted: true }
  assert.deepEqual(notices(missing, {}, { app: 'Codex' })[0], {
    kind: 'failure', text: 'Codex could not start.', details: 'No such file or directory', open: true,
  })
  // With a message in it, the App had started.
  const worked = { ...missing, timeline: [{ kind: 'message', role: 'user', text: 'hi' }] }
  assert.equal(notices(worked, {}, { app: 'Codex' })[0].text, 'This chat stopped unexpectedly.')
})

test('a chat that was cut off when RMA closed or restarted says so, and how to go on', () => {
  for (const [lastError, start] of [
    ['RMA was closed while this chat was working. Send a message to go on.', 'RMA was closed'],
    ['daemon restart', 'RMA restarted'],
  ]) {
    const [row] = notices({ status: 'failed', lastError }, {})
    assert.ok(row.text.startsWith(start) && row.text.endsWith('Send a message to go on.'), row.text)
    assert.equal(row.details, '')
  }
})

test('a waiting chat says the same words in its header as on its question card', async () => {
  const { questionOutcome } = await import('./chat-question.js')
  assert.equal(statusLine('waiting').label, questionOutcome({ pending: true }).label)
})
