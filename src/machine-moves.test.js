import assert from 'node:assert/strict'
import test from 'node:test'
import { createMoves, firstChoice, lookLines, machinesFor, mayLeave, moveShare, moveTrouble, moveWords } from './machine-moves.js'

const device = (id, more = {}) => ({ id, name: id, kind: 'machine', platform: 'linux', online: true, ...more })
const devices = [
  device('desk', { kind: 'desktop', platform: 'windows' }), device('box'), device('attic', { online: false }),
  device('laptop', { kind: 'desktop' }), device('phone', { kind: 'phone', platform: 'android' }), device('swapped', { problem: 'key_changed' }),
]

test('a chat can go to every machine but its own, and home to this computer', () => {
  const ids = (from) => machinesFor(devices, { from, thisDevice: 'desk' }).map((machine) => machine.id)
  assert.deepEqual(ids(null), ['attic', 'box', 'swapped'])
  assert.deepEqual(ids('box'), ['desk', 'attic', 'swapped'])
  const there = machinesFor(devices, { from: 'box', thisDevice: 'desk' })
  assert.equal(there[0].name, 'this computer')
  assert.equal(firstChoice(there, 'attic'), 'desk', 'one that is offline is not chosen')
  assert.equal(firstChoice(machinesFor(devices, { thisDevice: 'desk' }), 'swapped'), 'box', 'nor one whose key changed')
  assert.equal(firstChoice([], null), null)
})

test('a worker, a chat of a bot and one that moved already do not leave', () => {
  const cloud = { state: 'online', account: { id: 'me' } }
  const machines = [{ id: 'box' }]
  const may = (chat, more = {}) => mayLeave({ id: 'a', ...chat }, { access: 'here', cloud, machines, ...more })
  assert.equal(may({}), true)
  assert.equal(may({}, { access: 'remote' }), true)
  for (const chat of [{ parent: { chat: 'b' } }, { botId: 'b' }, { shared: true }, { movedTo: { device: 'box', chat: 'c' } }]) assert.equal(may(chat), false)
  assert.equal(may({}, { access: 'offline' }), false)
  assert.equal(may({}, { machines: [] }), false)
  assert.equal(may({}, { cloud: { state: 'signed_out' } }), false)
})

test('the look says where it works, what goes and what stays', () => {
  const lines = lookLines({
    signed_in: false, commits: 1, lands: { how: 'worktree', folder: '/srv/shop' },
    load: { changed: 2, new: 0, bytes: 5 * 1024 * 1024, stays: ['node_modules/', '.env', 'dist/', 'tmp/'], stays_total: 6 },
  }, { app: 'Codex' })
  assert.deepEqual(lines.map((line) => line.label), ['Works in', 'Goes along', 'Stays', 'Sign-in'])
  assert.deepEqual([lines[0].before, lines[0].path, lines[0].text], ['A worktree of ', '/srv/shop', 'which stays as it is'])
  const inPlace = lookLines({ signed_in: true, private: true, lands: { how: 'folder', folder: '/srv/shop' }, load: { changed: 1, new: 0, stays: [], stays_total: 0, own_git: ['vendor/lib'] } }, { app: 'Codex' })
  assert.equal(inPlace[0].text, 'where your unsaved changes are added')
  assert.deepEqual(inPlace.slice(2).map((line) => [line.label, line.path]), [['Stays', 'vendor/lib'], ['Seen by', undefined]])
  assert.match(lines[1].text, /^The conversation, 1 commit and 2 changed files, 5/)
  assert.deepEqual([lines[2].path, lines[2].text], ['node_modules, .env, dist', 'and 3 more, ignored by Git'])
  const talk = lookLines({ signed_in: true, lands: null, load: null, commits: 0 }, { app: 'Codex' })
  assert.deepEqual(talk, [{ label: 'Goes along', text: 'The conversation' }])
})

test('each refusal names the machine that can be helped', () => {
  const ends = { to: { id: 'box', name: 'box' }, from: { id: 'desk', name: 'this computer' }, app: 'Codex' }
  const says = (error) => moveTrouble(error, ends)
  assert.deepEqual(says({ status: 409, code: 'too-old' }), { text: 'box needs a newer RMA first.', machine: 'box', action: 'Update it in Machines' })
  assert.equal(says({ status: 409, code: 'no-app' }).text, 'Codex is not installed on box.')
  assert.equal(says({ status: 503, code: 'offline', message: 'box is offline' }).machine, undefined)
  assert.deepEqual([says({ status: 404 }).text, says({ status: 404 }).machine], ['This computer needs a newer RMA first.', 'desk'])
  assert.equal(says({ status: 409, code: 'no-git', message: 'only a chat in a Git project can move.' }).text, 'Only a chat in a Git project can move.')
})

test('how far it is', () => {
  const names = { to: 'box', from: 'this computer' }
  assert.equal(moveWords({ step: 'opening' }, names), 'Opening it on box')
  assert.equal(moveWords({ step: 'opening', unsure: true }, names), 'It may be on box already. Waiting for box to answer')
  assert.equal(moveWords({ step: 'sending', sent: 1, total: 2, away: true }, names), 'Waiting for this computer to answer')
  assert.deepEqual([{ step: 'packing' }, { step: 'sending', sent: 1, total: 4 }, { step: 'sending', sent: 0, total: 0 }, { step: 'opening' }].map(moveShare), [0, 0.25, 0, 1])
})

// ---- the moves under way ----

function bench(kept) {
  const box = new Map(kept ? [['rma-moving-chats', JSON.stringify(kept)]] : [])
  const storage = { getItem: (key) => box.get(key) ?? null, setItem: (key, value) => box.set(key, value), removeItem: (key) => box.delete(key) }
  const due = []
  const moves = createMoves({
    storage,
    later: (run) => { due.push(run); return run },
    cancel: (run) => { if (due.includes(run)) due.splice(due.indexOf(run), 1) },
  })
  const asked = []
  const ended = []
  const answers = {}
  const connect = () => moves.connect({
    async call(from, method, path) {
      asked.push(`${from ?? 'here'} ${method} ${path}`)
      const answer = answers[`${method} ${path}`]
      if (answer instanceof Error) throw answer
      return answer
    },
    ended: (move, seen) => ended.push({ ...move, seen }),
  })
  const tick = async () => {
    for (const run of due.splice(0)) await run()
  }
  return { moves, asked, ended, answers, connect, tick, saved: () => box.get('rma-moving-chats') ?? null, waits: () => due.length }
}
const wanted = { chat: 'a', title: 'Fix it', harness: 'codex', from: 'attic', to: 'box', name: 'box', asked: true }

test('a move is followed to its end, and what ended is the chat that left', async () => {
  const { moves, answers, connect, tick, ended, saved } = bench()
  connect()
  answers['POST /sessions/a/move'] = { machine: 'box', step: 'packing', sent: 0, total: 0 }
  await moves.start(wanted)
  assert.match(saved(), /"chat":"a"/)
  answers['GET /sessions/a/move'] = { move: { machine: 'box', step: 'sending', sent: 5, total: 10 } }
  await tick()
  assert.deepEqual([moves.read().get('a').step, moves.read().get('a').sent], ['sending', 5])
  answers['GET /sessions/a/move'] = { move: { machine: 'box', step: 'done', sent: 10, total: 10, chat: 'b', folder: '/srv/shop' } }
  await tick()
  assert.equal(ended.length, 1)
  assert.deepEqual([ended[0].chat, ended[0].there, ended[0].from, ended[0].seen], ['a', 'b', 'attic', false])
  assert.equal(moves.read().size, 0)
  assert.equal(saved(), null)
})

test('a machine that does not answer is waited for, and a lost connection is taken up again', async () => {
  const { moves, answers, connect, tick, ended, waits } = bench([wanted])
  const leave = connect()
  answers['GET /sessions/a/move'] = Object.assign(new Error('gone'), { status: 503 })
  await tick()
  assert.equal(moves.read().get('a').away, true)
  assert.equal(waits(), 1)
  leave()
  await tick()
  assert.equal(waits(), 0)
  connect()
  answers['GET /sessions/a/move'] = { move: null }
  answers['GET /sessions/a'] = { id: 'a', moved_to: { device: 'box', chat: 'b' } }
  await tick()
  assert.equal(ended[0].there, 'b')
})

test('a daemon that forgot the move left the chat where it was', async () => {
  const { moves, answers, connect, tick, ended } = bench([wanted])
  connect()
  answers['GET /sessions/a/move'] = { move: null }
  answers['GET /sessions/a'] = { id: 'a' }
  await tick()
  assert.equal(ended[0].step, 'failed')
  assert.equal(moves.read().get('a').code, 'cut-short', 'it stays to be read')
  moves.forget('a')
  assert.equal(moves.read().size, 0)
})

test('calling off never undoes a move that has just arrived', async () => {
  const { moves, ended, answers, connect } = bench([wanted])
  connect()
  answers['DELETE /sessions/a/move'] = Object.assign(new Error('there'), { status: 409, code: 'arrived' })
  answers['GET /sessions/a/move'] = { move: { machine: 'box', step: 'done', chat: 'b' } }
  assert.equal(await moves.callOff('a'), null)
  assert.equal(ended[0].there, 'b')
  const other = bench([wanted])
  other.connect()
  other.answers['DELETE /sessions/a/move'] = { id: 'a' }
  assert.deepEqual(await other.moves.callOff('a'), { id: 'a' })
  assert.equal(other.moves.read().size, 0)
  assert.equal(other.waits(), 0)
})

test('a window that follows a move keeps its end until it is left', async () => {
  const { moves, answers, connect, tick, ended } = bench([wanted])
  connect()
  const leave = moves.watch('a')
  answers['GET /sessions/a/move'] = { move: { machine: 'box', step: 'done', chat: 'b' } }
  await tick()
  assert.equal(ended[0].seen, true)
  assert.equal(moves.read().get('a').there, 'b')
  leave()
  assert.equal(moves.read().size, 0)
})

test('a move that may have arrived is waited for, or the chat goes on here', async () => {
  const { moves, asked, answers, connect, tick } = bench([wanted])
  connect()
  answers['GET /sessions/a/move'] = { move: null }
  answers['GET /sessions/a'] = { id: 'a', moving_to: { device: 'box', chat: 'b' } }
  await tick()
  assert.deepEqual([moves.read().get('a').step, moves.read().get('a').unsure], ['opening', true])
  answers['POST /sessions/a/move/stay'] = { id: 'a' }
  assert.deepEqual(await moves.stay('a', 'attic'), { id: 'a' })
  assert.ok(asked.includes('attic POST /sessions/a/move/stay'))
  assert.equal(moves.read().size, 0)
})

test('a move begun elsewhere is followed too, and leaves quietly when it was called off', async () => {
  const { moves, answers, connect, tick, ended } = bench()
  connect()
  const { asked: _asked, ...seen } = wanted
  moves.adopt(seen)
  answers['GET /sessions/a/move'] = { move: { machine: 'box', step: 'sending', sent: 1, total: 2 } }
  await tick()
  moves.adopt(seen)
  assert.equal(moves.read().get('a').sent, 1, 'it is not begun anew')
  answers['GET /sessions/a/move'] = { move: null }
  answers['GET /sessions/a'] = { id: 'a' }
  await tick()
  assert.deepEqual([ended.length, moves.read().size], [0, 0])
})

test('two windows keep each other\'s moves', async () => {
  const { moves, answers, connect, saved } = bench([{ ...wanted, chat: 'z' }])
  answers['POST /sessions/a/move'] = { machine: 'box', step: 'packing', sent: 0, total: 0 }
  answers['DELETE /sessions/a/move'] = { id: 'a' }
  const leave = connect()
  await moves.start(wanted)
  assert.deepEqual(JSON.parse(saved()).map((row) => row.chat).sort(), ['a', 'z'])
  await moves.callOff('a')
  assert.deepEqual(JSON.parse(saved()).map((row) => row.chat), ['z'])
  leave()
})
