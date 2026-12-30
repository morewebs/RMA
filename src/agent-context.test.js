import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import { CONTEXT_KEYS, contextStore, readContext } from './agent-context.js'

const defaults = { tab_notes: true, plugin_instructions: true, add_servers: false }

/** A daemon whose answers wait until the test lets them go. */
function daemon({ current = defaults, hold = false } = {}) {
  let kept = current
  const waiting = []
  const puts = []
  const later = (answer) =>
    hold ? new Promise((resolve, reject) => waiting.push({ resolve: () => resolve(answer()), reject })) : Promise.resolve().then(answer)
  return {
    puts, waiting,
    refuse: null,
    agentContext() {
      return later(() => ({ current: kept, defaults }))
    },
    setAgentContext(wanted) {
      puts.push(wanted)
      return later(() => {
        if (this.refuse) throw this.refuse
        kept = wanted
        return { current: kept, defaults }
      })
    },
  }
}

const opened = async (api) => {
  const seen = []
  const store = contextStore(api, (now) => seen.push(now))
  await store.load()
  return { store, seen }
}

test('each choice is saved as one whole answer, and only that one moves', async () => {
  for (const key of CONTEXT_KEYS) {
    const api = daemon()
    const { store } = await opened(api)
    assert.equal(store.get().state, 'ready')
    await store.choose(key, !defaults[key])
    assert.deepEqual(api.puts, [{ ...defaults, [key]: !defaults[key] }])
    assert.deepEqual(store.get().current, api.puts[0])
    assert.equal(store.get().saving, null)
  }
})

test('a refused change keeps what was confirmed, and says so', async () => {
  const api = daemon()
  const { store } = await opened(api)
  api.refuse = new Error('disk full')
  await store.choose('add_servers', true)
  assert.deepEqual(store.get().current, defaults)
  assert.ok(store.get().error)
  assert.equal(store.get().saving, null)
  api.refuse = null
  await store.choose('add_servers', true)
  assert.equal(store.get().error, null)
  assert.equal(store.get().current.add_servers, true)
})

test('reset is one save of the defaults the daemon gave, also after a reload', async () => {
  const api = daemon({ current: { tab_notes: false, plugin_instructions: false, add_servers: true } })
  const { store } = await opened(api)
  await store.reset()
  assert.deepEqual(api.puts, [defaults])
  assert.deepEqual(store.get().current, defaults)
  const again = await opened(api)
  assert.deepEqual(again.store.get().current, defaults)
})

test('while one change is on its way there is no other', async () => {
  const api = daemon({ hold: true })
  const store = contextStore(api, () => {})
  const loading = store.load()
  assert.equal(store.choose('tab_notes', false), undefined, 'nothing is known yet')
  api.waiting.shift().resolve()
  await loading
  const saving = store.choose('tab_notes', false)
  assert.equal(store.get().saving, 'tab_notes')
  assert.equal(store.reset(), undefined)
  assert.equal(api.puts.length, 1)
  api.waiting.shift().resolve()
  await saving
  assert.equal(store.get().current.tab_notes, false)
})

test('a late answer says nothing: not after a newer one, nor once the page is gone', async () => {
  const api = daemon({ hold: true })
  const store = contextStore(api, () => {})
  const first = store.load()
  const second = store.load()
  api.waiting[1].resolve()
  await second
  assert.equal(store.get().state, 'ready')
  api.waiting[0].reject(new Error('timed out'))
  await first
  assert.equal(store.get().state, 'ready')
  const third = store.load()
  store.close()
  api.waiting[2].resolve()
  await third
  assert.equal(store.get().state, 'loading')
})

test('an older daemon offers nothing, and nothing is taken for on', async () => {
  const missing = Object.assign(new Error('not found'), { status: 404 })
  const { store } = await opened({ agentContext: () => Promise.reject(missing) })
  assert.equal(store.get().state, 'absent')
  assert.equal(store.get().current, null)
  for (const answer of [null, {}, { current: defaults }, { current: { ...defaults, add_servers: undefined }, defaults }]) {
    assert.equal(readContext(answer), null)
  }
  const { store: away } = await opened({ agentContext: () => Promise.reject(new Error('no answer')) })
  assert.equal(away.get().state, 'failed')
})

test('the page asks this computer, and only once it is open', () => {
  const page = readFileSync(new URL('./settings-pages/Context.jsx', import.meta.url), 'utf8')
  assert.match(page, /!off\('context'\) && <Choices/)
  assert.doesNotMatch(page, /\.device\(|machineId|\u2014/)
  for (const key of CONTEXT_KEYS) assert.match(page, new RegExp(`choice\\('${key}'`))
})
