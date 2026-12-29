import assert from 'node:assert/strict'
import test from 'node:test'
import { createTerminals } from './terminals.js'

const view = (id, more) => ({ id, title: '', shell: 'bash', folder: '/srv', cols: 80, rows: 24, ended: null, busy: false, ...more })
const calm = () => new Promise((resolve) => setImmediate(resolve))

function machine(open = []) {
  const there = new Map(open.map((each) => [each.id, each]))
  const timers = new Map()
  let n = 0
  const closed = []
  const client = {
    list: async () => ({ terminals: [...there.values()], shells: [{ id: 'bash', name: 'bash' }] }),
    open: async ({ folder }) => { const made = view(`t${++n}`, { folder }); there.set(made.id, made); return made },
    close: async (id) => { closed.push(id); there.delete(id) },
  }
  const terminals = createTerminals({ client, later: (fn) => { timers.set(++n, fn); return n }, cancel: (id) => timers.delete(id), makeKey: () => `k${++n}` })
  return { terminals, client, there, closed, timers, ids: () => terminals.get().tabs.map((tab) => tab.id) }
}

test('what is open there is listed, except what ended well', async () => {
  const { terminals, ids } = machine([view('a'), view('b', { ended: 0 }), view('c', { ended: 2 })])
  await terminals.refresh()
  assert.equal(terminals.get().phase, 'ready')
  assert.deepEqual(ids(), ['a', 'c'])
})

test('a new one is started once, though its screen may ask twice', async () => {
  const { terminals, there, ids } = machine()
  await terminals.refresh()
  const key = terminals.add({ folder: '/srv/shop' })
  assert.deepEqual(ids(), [null])
  const [one, two] = await Promise.all([terminals.start(key, { cols: 80, rows: 24 }), terminals.start(key, { cols: 80, rows: 24 })])
  assert.equal(one.id, two.id)
  assert.equal(there.size, 1)
  await terminals.refresh()
  assert.deepEqual(ids(), [one.id])
  assert.equal(terminals.get().tabs[0].key, key, 'its screen stays the same one')
})

test('one that was closed while it started ends there too', async () => {
  const { terminals, closed } = machine()
  const key = terminals.add()
  const started = terminals.start(key, { cols: 80, rows: 24 })
  await terminals.close(key)
  assert.equal(await started, null)
  await calm()
  assert.equal(closed.length, 1)
})

test('a shell at rest ends at once; one at work can be brought back', async () => {
  const { terminals, closed, there, timers, ids } = machine([view('rest'), view('work', { busy: true }), view('last')])
  await terminals.refresh()
  let back = null
  await terminals.close('rest', (undo) => { back = undo })
  assert.equal(back, null)
  assert.deepEqual(closed, ['rest'])

  await terminals.close('work', (undo) => { back = undo })
  assert.deepEqual(ids(), ['last'])
  await terminals.refresh()
  assert.deepEqual(ids(), ['last'], 'the list there still has it, and that brings nothing back')
  assert.equal(back(), true)
  assert.deepEqual(ids(), ['work', 'last'])
  assert.equal(timers.size, 0)

  await terminals.close('work', () => {})
  for (const run of [...timers.values()]) run()
  await calm()
  assert.equal(there.has('work'), false)
})

test('a machine that cannot say whether it is at work is asked to wait too', async () => {
  const { terminals } = machine([view('a', { busy: null })])
  await terminals.refresh()
  let told = 0
  await terminals.close('a', () => { told += 1 })
  assert.equal(told, 1)
})

test('one that another device closed goes, and an older RMA is told apart from silence', async () => {
  const { terminals, there, client, ids } = machine([view('a'), view('b')])
  await terminals.refresh()
  there.delete('a')
  await terminals.refresh()
  assert.deepEqual(ids(), ['b'])
  terminals.patch('b', { shown: true })
  there.delete('b')
  await terminals.refresh()
  assert.deepEqual(ids(), ['b'], 'the one being read keeps its text')
  client.list = async () => { throw new TypeError('Failed to fetch') }
  await terminals.refresh()
  assert.equal(terminals.get().phase, 'ready')
  client.list = async () => { throw Object.assign(new Error('Not found'), { status: 404 }) }
  await terminals.refresh()
  assert.equal(terminals.get().phase, 'old')
})
