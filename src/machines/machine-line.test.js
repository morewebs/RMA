import assert from 'node:assert/strict'
import test from 'node:test'
import {
  UPDATE_AWAY_MS, chatsOn, diskLow, endsWords, handUpdate, machineLine, riskLines, size, splitDevices, updateFor, windowsCommand,
} from './machine-line.js'

const GB = 1024 ** 3
const server = { id: 's', name: 'hetzner-1', kind: 'machine', platform: 'linux', online: true }
const entry = (status, more = {}) => ({ state: 'ready', at: 1_000, status: { release: '0.6.28', latest: '0.6.28', updates: 'here', ...status }, ...more })
const said = (args) => machineLine({ device: server, now: 1_000, ...args })
const working = { session: { id: 'a' }, attention: null }
const asking = { session: { id: 'b' }, attention: { kind: 'approval' } }

test('an idle machine only says it is ready', () => {
  assert.deepEqual(said({ entry: entry() }), { tone: 'quiet', text: 'Ready', kind: 'ready' })
  assert.equal(said({}).kind, 'ready', 'and before it has answered')
})

test('one sentence, and the most urgent one', () => {
  const full = { free: 3 * GB, total: 480 * GB }
  assert.equal(said({ entry: entry({ disk: full }), chats: [asking] }).kind, 'disk')
  assert.equal(said({ entry: entry(), chats: [working, asking] }).text, '1 chat needs you')
  assert.equal(said({ entry: entry(), chats: [working, working] }).text, '2 chats working')
  assert.equal(said({ entry: entry({ pressure: 'memory' }), chats: [working] }).kind, 'working')
  assert.equal(said({ entry: entry({ pressure: 'memory' }) }).kind, 'pressure')
  assert.equal(said({ device: { ...server, problem: 'key_changed' }, entry: entry({ disk: full }) }).kind, 'key')
})

test('a machine that restarts for an update is not called offline until it takes too long', () => {
  const away = { ...server, online: false }
  const moving = entry({ update: { state: 'restarting', version: '0.6.29' } })
  assert.equal(said({ device: away, entry: moving }).text, 'Restarting on 0.6.29')
  assert.equal(said({ device: away, entry: moving, now: 1_000 + UPDATE_AWAY_MS }).kind, 'offline')
})

test('an update that did not start names both versions', () => {
  const back = entry({ update: { state: 'failed', version: '0.6.29', back_on: '0.6.28' } })
  assert.equal(said({ entry: back }).text, '0.6.29 did not start, so it is back on 0.6.28')
})

test('an update that never got as far as starting says what stopped it', () => {
  const stopped = (reason) => said({ entry: entry({ update: { state: 'failed', version: '0.6.29', reason } }) }).text
  assert.equal(stopped('download'), '0.6.29 could not be downloaded, so it stays on 0.6.28')
  assert.match(stopped('check'), /not signed by RMA/)
  assert.match(stopped('space'), /disk space/)
})

test('a machine nothing keeps running asks for one update by hand, once there is a newer release', () => {
  assert.equal(said({ entry: entry({ updates: 'hand', latest: '0.6.29' }) }).kind, 'old')
  assert.equal(said({ entry: entry({ updates: 'hand', latest: null }) }).kind, 'ready')
})

test('a Mac that is away may be asleep, and this computer is never offline to itself', () => {
  assert.match(said({ device: { ...server, platform: 'macos', online: false } }).text, /may be asleep/)
  assert.equal(said({ device: { ...server, online: false }, here: true, kept: false }).kind, 'open-only')
  assert.equal(said({ device: { ...server, kind: 'desktop' }, here: true }).kind, 'alone')
})

test('an update is offered only where it can be pressed', () => {
  const behind = entry({ latest: '0.6.29' })
  assert.equal(updateFor(server, behind), '0.6.29')
  assert.equal(updateFor({ ...server, online: false }, behind), null)
  assert.equal(updateFor(server, entry({ latest: '0.6.29', updates: 'app' })), null)
  assert.equal(updateFor(server, entry({ latest: '0.6.29', update: { state: 'downloading' } })), null)
  assert.equal(updateFor(server, entry({ latest: '0.6.29', update: { state: 'failed' } })), '0.6.29')
  assert.equal(updateFor(server, entry({ latest: '0.6.29', updates: 'hand' })), null)
  assert.equal(updateFor(server, { state: 'old' }), null)
})

test('this computer leads, what just joined follows, and a missing name breaks nothing', () => {
  const rows = [{ id: 'b', kind: 'machine', name: 'b' }, { id: 'me', kind: 'desktop', platform: 'windows', name: 'z' },
    { id: 'x', kind: 'machine' }, { id: 'new', kind: 'machine', name: 'y' }, { id: 'p', kind: 'phone', platform: 'ios' }, { id: 'w', kind: 'web' }]
  const { machines, others } = splitDevices(rows, 'me', { joined: new Set(['new']) })
  assert.deepEqual(machines.map((device) => device.id), ['me', 'new', 'x', 'b'])
  assert.deepEqual(others.map((device) => device.id).sort(), ['p', 'w'])
  assert.deepEqual(splitDevices(null, 'me'), { machines: [], others: [] })
})

test('a chat counts on the machine that runs it', () => {
  const sessions = [{ id: 'a', executor: 's', status: 'working' }, { id: 'b', status: 'working' },
    { id: 'c', executor: 's', status: 'idle' }, { id: 'd', executor: 's', status: 'working', archived: true }]
  assert.deepEqual(chatsOn(sessions, {}, 's', 'me').map((row) => row.session.id), ['a'])
  assert.deepEqual(chatsOn(sessions, {}, 'me', 'me').map((row) => row.session.id), ['b'])
  assert.deepEqual(chatsOn(sessions, { a: { status: 'idle' } }, 's', 'me'), [], 'what the open chat says is newer')
})

test('a restart says what it ends', () => {
  assert.equal(endsWords(2, 1), '2 chats and 1 terminal')
  assert.equal(endsWords(1, 0), '1 chat')
  assert.equal(endsWords(0, 3), '3 terminals')
  assert.equal(endsWords(0, undefined), null, 'an older machine does not count its terminals')
})

test('disk space', () => {
  assert.equal(diskLow({ free: 4 * GB, total: 20 * GB }), true)
  assert.equal(diskLow({ free: 60 * GB, total: 2000 * GB }), false)
  assert.equal(diskLow(null), false)
  assert.equal(size(61.4 * GB), '61 GB')
  assert.equal(size(3.25 * GB), '3.3 GB')
  assert.equal(size(300 * 1024 ** 2), '300 MB')
})

test('what may take a machine offline is said for its own system', () => {
  assert.match(riskLines({ system: 'macos', risks: ['login'] })[0], /logs in on this Mac/)
  assert.deepEqual(riskLines({ system: 'linux', risks: ['something newer'] }), [])
})

test('the Windows command carries the same one-time code, and nothing else', () => {
  assert.equal(windowsCommand('curl -fsSL https://rma.sh/install.sh | sh -s -- mwe_ab-C_1'),
    "$env:RMA_CODE='mwe_ab-C_1'; irm https://rma.sh/install.ps1 | iex")
  assert.equal(windowsCommand("curl x | sh -s -- mwe_a';calc"), null)
  assert.match(handUpdate('windows'), /install\.ps1/)
})
