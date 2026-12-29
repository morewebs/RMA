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
  let open = []
  let changed = () => {}
  const storage = { value: kept, getItem() { return this.value }, setItem(_, value) { this.value = value } }
  const sites = createSites({
    call: async (method, path, body) => {
      calls.push([method, path, body])
      if (method === 'GET') return { sites: [{ id: 'site-9', machine: 'box', port: 3000, at }] }
      return method === 'POST' ? { id: 'site-1', at, ...body } : { ok: true }
    },
    tabs: { open: () => open, subscribe: (listener) => { changed = listener } },
    storage,
    setTimer: (work, ms) => { clock += 1; timers.set(clock, { work, ms }); return clock },
    clearTimer: (id) => timers.delete(id),
    setBeat: () => {},
  })
  return { sites, calls, timers, storage, show: (...urls) => { open = urls.map((url, key) => ({ key, url })).filter(({ url }) => url !== undefined); changed() } }
}

test('a site opens on its own port, or says that it moved', async () => {
  const same = setup()
  assert.deepEqual(await same.sites.open('box', 'http://localhost:3000/a'), { address: 'http://localhost:3000/a', moved: false, port: 3000 })
  assert.deepEqual(same.calls, [['POST', '/sites', { machine: 'box', port: 3000 }]])
  const other = setup({ at: 13000 })
  assert.deepEqual(await other.sites.open('box', 'http://localhost:3000/a'), { address: 'http://localhost:13000/a', moved: true, port: 3000 })
})

test('a site stays while its tab is somewhere else, to sign in for one', async () => {
  const { sites, timers, show } = setup()
  await sites.open('box', 'http://localhost:3000/')
  show('http://localhost:3000/login')
  show('https://github.com/login/oauth')
  assert.equal(timers.size, 0)
  show()
  assert.equal(timers.size, 1)
})

test('a site that is opened again, or in another browser, is not closed under it', async () => {
  const { sites, timers, show } = setup()
  await sites.open('box', 'http://localhost:3000/')
  show('http://localhost:3000/')
  show()
  assert.equal(timers.size, 1)
  await sites.open('box', 'http://localhost:3000/', { elsewhere: true })
  assert.equal(timers.size, 0)
  show('http://localhost:3000/')
  show()
  assert.equal(timers.size, 0)
})

test('a site gives a port back to a page of this computer', async () => {
  const { sites, calls, storage } = setup()
  await sites.giveBack('http://localhost:3000/')
  assert.deepEqual(calls, [], 'no site was ever there')
  await sites.open('box', 'http://localhost:3000/')
  await sites.giveBack('http://localhost:3000/')
  assert.deepEqual(calls.at(-1), ['DELETE', '/sites/site-9', undefined])
  assert.equal(storage.value, '[]')
})

test('a site closes a while after its last tab, and not when one comes back', async () => {
  const { sites, calls, timers, show } = setup()
  await sites.open('box', 'http://localhost:3000/')
  assert.equal(timers.size, 0, 'no tab has shown it yet')
  show('http://localhost:3000/cart', 'https://example.com/')
  show(undefined, 'https://example.com/')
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
  for (const code of ['silent', 'offline', 'too-old', 'refused', 'unknown', 'key-changed', 'failed']) {
    assert.match(siteTrouble({ code }, at).title, /hetzner-1/, code)
  }
  assert.match(siteTrouble({ body: { code: 'too-old' } }, at).machines, /Update/)
  assert.match(siteTrouble({ code: 'cut-off' }, at).title, /This device/)
  assert.match(siteTrouble(new Error('x'), at).title, /did not open/)
})
