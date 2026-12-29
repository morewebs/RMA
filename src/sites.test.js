import assert from 'node:assert/strict'
import test from 'node:test'
import { LET_GO_MS, addressHere, createSites, localPort, siteTrouble } from './sites.js'

test('only an address that means "this computer" is a site', () => {
  for (const [address, port] of [
    ['http://localhost:3000/cart?x=1', 3000],
    ['http://127.0.0.1:5173', 5173],
    ['http://0.0.0.0:8080/', 8080],
    ['http://[::1]:4321/', 4321],
    ['https://shop.localhost:8443/', 8443],
    ['http://localhost/', 80],
    ['https://localhost/', 443],
    ['http://192.168.1.4:3000/', null],
    ['https://localhost.example.com:3000/', null],
    ['ftp://localhost:21/', null],
    ['not an address', null],
  ]) assert.equal(localPort(address), port, address)
})

test('a page keeps everything but the port, and a name of its own', () => {
  assert.equal(addressHere('http://0.0.0.0:3000/cart?x=1#top', 13000), 'http://localhost:13000/cart?x=1#top')
  assert.equal(addressHere('http://127.0.0.1:3000/', 3000), 'http://localhost:3000/')
  assert.equal(addressHere('https://shop.localhost:3000/a', 13000), 'https://shop.localhost:13000/a')
})

function setup({ kept = null, at = 3000 } = {}) {
  const calls = []
  const timers = new Map()
  let clock = 0
  let addresses = []
  let changed = () => {}
  const storage = { value: kept, getItem() { return this.value }, setItem(_, value) { this.value = value } }
  const sites = createSites({
    call: async (method, path, body) => {
      calls.push([method, path, body])
      return method === 'POST' ? { id: 'site-1', at, ...body } : { ok: true }
    },
    tabs: { addresses: () => addresses, subscribe: (listener) => { changed = listener } },
    storage,
    setTimer: (work, ms) => { clock += 1; timers.set(clock, { work, ms }); return clock },
    clearTimer: (id) => timers.delete(id),
    setBeat: () => {},
  })
  return { sites, calls, timers, storage, show: (...next) => { addresses = next; changed() } }
}

test('a site opens on its own port, or says that it moved', async () => {
  const same = setup()
  assert.deepEqual(await same.sites.open('box', 'http://localhost:3000/a'), { address: 'http://localhost:3000/a', moved: false, port: 3000 })
  assert.deepEqual(same.calls, [['POST', '/sites', { machine: 'box', port: 3000 }]])
  const other = setup({ at: 13000 })
  assert.deepEqual(await other.sites.open('box', 'http://localhost:3000/a'), { address: 'http://localhost:13000/a', moved: true, port: 3000 })
})

test('a site closes a while after its last tab, and not when one comes back', async () => {
  const { sites, calls, timers, show } = setup()
  await sites.open('box', 'http://localhost:3000/')
  assert.equal(timers.size, 0, 'no tab has shown it yet')
  show('http://localhost:3000/cart', 'https://example.com/')
  show('https://example.com/')
  assert.equal(timers.size, 1)
  show('http://localhost:3000/')
  assert.equal(timers.size, 0)
  show()
  const [{ work, ms }] = timers.values()
  assert.equal(ms, LET_GO_MS)
  work()
  assert.deepEqual(calls.at(-1), ['DELETE', '/sites/site-1', undefined])
})

test('a tab from before a restart finds its site on the same port', async () => {
  const kept = JSON.stringify([{ machine: 'box', port: 3000, at: 13000 }, { nonsense: true }])
  const { sites, calls } = setup({ kept, at: 13000 })
  await sites.ready('http://localhost:13000/cart')
  assert.deepEqual(calls, [['POST', '/sites', { machine: 'box', port: 3000, at: 13000 }]])
  await sites.ready('http://localhost:3000/')
  await sites.ready('https://example.com/')
  assert.equal(calls.length, 1, 'a page of this computer is left alone')
})

test('every trouble has words that name the machine', () => {
  const at = { port: 3000, name: 'hetzner-1' }
  for (const code of ['silent', 'offline', 'too-old', 'refused', 'unknown', 'failed']) {
    assert.match(siteTrouble({ code }, at).title, /hetzner-1/, code)
  }
  assert.equal(siteTrouble({ body: { code: 'too-old' } }, at).update, true)
  assert.match(siteTrouble(new Error('x'), at).title, /did not open/)
})
