import assert from 'node:assert/strict'
import test from 'node:test'
import { HERE, choicesOf, createConnectedApps, readApps, sourcesKey, sourcesOf, standing } from './apps.js'

const permissions = [{ id: 'chats:read', label: 'Read your chats' }, { id: 'chats:permissions', label: 'Choose how much chats may do without asking' }]
const app = (more = {}) => ({ id: 'a1', name: 'Cursor', state: 'waiting', asked: ['chats:read', 'chats:permissions'], granted: [], last_seen: 1000, ...more })
const failing = (status) => ({ call: async () => { throw Object.assign(new Error('no'), { status }) } })

/** A computer that keeps one list and remembers what it was asked. */
function computer(apps) {
  const asked = []
  let held = apps
  return {
    asked,
    set: (to) => { held = to },
    call: async (method, path, body) => {
      asked.push([method, path, body])
      if (method === 'GET') return { permissions, apps: held }
      const id = path.split('/').at(-1)
      if (method === 'DELETE') { held = held.filter((one) => one.id !== id); return null }
      held = held.map((one) => (one.id === id ? { ...one, state: body.state, granted: body.granted ?? [] } : one))
      return held.find((one) => one.id === id)
    },
  }
}

test('a state this console does not know is not an allowed one', () => {
  assert.equal(readApps({ permissions, apps: [app({ state: 'paused' })] }).apps[0].state, 'waiting')
  assert.throws(() => readApps({ apps: [] }), /cannot read/)
})

test('the computers are this one and the online machines, once each', () => {
  const api = { ready: true }
  const devices = [
    { id: 'd1', kind: 'machine', name: 'Desk', online: true },
    { id: 'd2', kind: 'machine', name: 'Studio', online: true },
    { id: 'd3', kind: 'machine', name: 'Asleep', online: false },
    { id: 'd4', kind: 'phone', name: 'Phone', online: true },
  ]
  const apiFor = (id) => ({ id })
  const ids = (more) => sourcesOf({ api, apiFor, devices, thisDevice: 'd1', local: true, ...more }).map(({ id }) => id)
  assert.deepEqual(ids(), [HERE, 'd2'])
  assert.deepEqual(ids({ devices: [], thisDevice: null }), [HERE])
  assert.deepEqual(ids({ local: false, thisDevice: 'd4' }), ['d1', 'd2'])
  assert.deepEqual(ids({ api: { ready: false } }), ['d2'])
  const sources = (rows) => sourcesOf({ api, apiFor, devices: rows, thisDevice: 'd1', local: true })
  assert.equal(sourcesKey(sources(devices)), sourcesKey(sources(devices.map((one) => ({ ...one, last_seen: 5 })))))
})

test('every switch starts on until there was an answer, and then as it was answered', () => {
  const on = (one) => choicesOf({ app: one, permissions }).map((choice) => choice.on)
  assert.deepEqual(on(app()), [true, true])
  assert.deepEqual(on(app({ state: 'refused' })), [true, true])
  assert.deepEqual(on(app({ state: 'allowed', granted: ['chats:read'] })), [true, false])
  assert.equal(choicesOf({ app: app({ asked: ['new:thing'] }), permissions })[0].label, 'new:thing')
})

test('a row says how it stands, and names the computer only when there are several', () => {
  const row = { app: { ...app({ state: 'allowed', granted: ['chats:read'] }), lastSeen: null }, source: { id: 'd2', name: 'Studio' } }
  assert.deepEqual(standing(row, false), ['Allowed 1 of the 2 things it asked for'])
  assert.deepEqual(standing(row, true), ['Allowed 1 of the 2 things it asked for', 'Studio'])
  const asked = { ...row, app: { ...row.app, state: 'refused', lastSeen: 1000 } }
  assert.deepEqual(standing(asked, false, 1000), ['Not allowed', 'last asked just now'])
  assert.deepEqual(standing({ ...row, source: { id: HERE, name: null } }, true)[1], 'This computer')
})

test('who waits comes first, and an answer shows at once', async () => {
  const desk = computer([app({ id: 'a0', name: 'Aider', state: 'refused' }), app()])
  const store = createConnectedApps()
  await store.setSources([{ id: HERE, name: null, api: desk }])
  assert.deepEqual(store.snapshot().rows.map((row) => row.key), ['here:a1', 'here:a0'])
  await store.allow(store.snapshot().rows[0], ['chats:read'])
  assert.deepEqual(desk.asked.at(-1), ['PUT', '/mcp-apps/a1', { state: 'allowed', granted: ['chats:read'] }])
  assert.deepEqual(store.snapshot().rows[0].app.granted, ['chats:read'])
  await store.remove(store.snapshot().rows[0])
  assert.deepEqual(store.snapshot().rows.map((row) => row.key), ['here:a0'])
})

test('a read that began before an answer does not put the old state back', async () => {
  const desk = computer([app()])
  const store = createConnectedApps()
  await store.setSources([{ id: HERE, name: null, api: desk }])
  const [row] = store.snapshot().rows
  let release
  const call = desk.call
  desk.call = (method, ...rest) => (method === 'GET'
    ? new Promise((resolve) => { release = () => resolve({ permissions, apps: [app()] }) })
    : call(method, ...rest))
  const slow = store.refresh()
  await store.refuse(row)
  release()
  await slow
  assert.equal(store.snapshot().rows[0].app.state, 'refused')
})

test('a refused answer is thrown, and changes nothing here', async () => {
  const store = createConnectedApps()
  const desk = computer([app()])
  await store.setSources([{ id: HERE, name: null, api: desk }])
  desk.call = failing(500).call
  await assert.rejects(store.allow(store.snapshot().rows[0], ['chats:read']))
  assert.equal(store.snapshot().rows[0].app.state, 'waiting')
})

test('an older RMA is asked again only on purpose, and a failure keeps what was known', async () => {
  const store = createConnectedApps()
  let reads = 0
  const old = { call: async () => { reads += 1; throw Object.assign(new Error('no'), { status: 404 }) } }
  const desk = computer([app()])
  await store.setSources([{ id: HERE, name: null, api: desk }, { id: 'd2', name: 'Studio', api: old }])
  assert.deepEqual(store.snapshot().old, ['Studio'])
  await store.refresh()
  assert.equal(reads, 1)
  await store.refresh({ all: true })
  assert.equal(reads, 2)
  desk.call = failing(0).call
  await store.refresh()
  assert.equal(store.snapshot().rows.length, 1)
  assert.equal(store.snapshot().failed.length, 1)
})

test('a computer that leaves takes its apps along', async () => {
  const store = createConnectedApps()
  const desk = { id: HERE, name: null, api: computer([]) }
  await store.setSources([desk, { id: 'd2', name: 'Studio', api: computer([app()]) }])
  assert.equal(store.snapshot().rows.length, 1)
  await store.setSources([desk])
  assert.equal(store.snapshot().rows.length, 0)
})
