import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { runInNewContext } from 'node:vm'

const scope = 'https://console.example/app/'
const appJs = `${scope}assets/web-aBcD_123.js`
const javascript = () => new Response('export {}', { headers: { 'Content-Type': 'text/javascript; charset=utf-8' } })
const source = readFileSync(new URL('../public/sw.js', import.meta.url), 'utf8')

function setup(network = javascript, { failWrite = false, build = null } = {}) {
  const listeners = new Map()
  const stored = new Map()
  const requests = []
  const urlOf = (request) => typeof request === 'string' ? request : request.url
  const cache = {
    match: async (request) => stored.get(urlOf(request))?.clone(),
    put: async (request, response) => {
      if (failWrite) throw new Error('storage quota')
      stored.set(urlOf(request), response)
    },
    keys: async () => [...stored.keys()].map((url) => ({ url })),
    delete: async ({ url }) => stored.delete(url),
  }
  runInNewContext(source.replace('const STARTUP_BUILD = null', `const STARTUP_BUILD = ${JSON.stringify(build)}`), {
    URL, AbortSignal,
    self: { registration: { scope }, skipWaiting: () => {}, addEventListener: (name, callback) => listeners.set(name, callback) },
    caches: { open: async () => cache },
    fetch: async (request) => { requests.push(urlOf(request)); return network(urlOf(request)) },
  })
  return {
    stored, requests,
    async install() {
      let pending
      listeners.get('install')({ waitUntil: (value) => { pending = value } })
      await pending
    },
    async fetch(request) {
      let response
      let pending
      listeners.get('fetch')?.({
        request,
        respondWith: (value) => { response = value },
        waitUntil: (value) => { pending = value },
      })
      const result = await response
      await pending
      return result
    },
  }
}

test('a built UI asset is fetched once and reused from browser storage', async () => {
  const worker = setup()
  assert.equal(await (await worker.fetch(new Request(appJs))).text(), 'export {}')
  assert.equal(await (await worker.fetch(new Request(appJs))).text(), 'export {}')
  const newer = `${scope}assets/web-NewHash1.js`
  await worker.fetch(new Request(newer))
  assert.deepEqual(worker.requests, [appJs, newer], 'a new build hash fetches new bytes')
})

test('the worker does not handle pages, APIs, sign-in or other non-UI requests', async () => {
  const worker = setup()
  for (const request of [
    new Request(scope),
    new Request(`${scope}index.html?code=mock-code`),
    new Request(`${scope}sw.js`),
    new Request(`${scope}assets/plain.css`),
    new Request(`${scope}assets/inside/web-aBcD_123.js`),
    new Request(`${scope}sync/sessions/chat/events`),
    new Request('https://peer.example/app/assets/web-aBcD_123.js'),
    new Request(`${appJs}?user=mock`),
    new Request(appJs, { method: 'POST' }),
    new Request(appJs, { headers: { Authorization: 'Bearer mock' } }),
    new Request(appJs, { headers: { Range: 'bytes=0-99' } }),
    new Request(appJs, { cache: 'no-store' }),
  ]) {
    assert.equal(await worker.fetch(request), undefined, request.url)
  }
  assert.equal(worker.requests.length, 0)
})

test('error pages, HTML fallbacks and private responses never enter storage', async () => {
  for (const response of [
    () => new Response('Missing', { status: 404 }),
    () => new Response('<html>Missing</html>', { headers: { 'Content-Type': 'text/html' } }),
    () => new Response('private', { headers: { 'Content-Type': 'text/javascript', 'Cache-Control': 'private' } }),
    () => new Response('no store', { headers: { 'Content-Type': 'text/javascript', 'Cache-Control': 'no-store' } }),
  ]) {
    const worker = setup(response)
    await worker.fetch(new Request(appJs))
    assert.equal(worker.stored.size, 0)
  }
})

test('storage failure is invisible to the asset request', async () => {
  const worker = setup(javascript, { failWrite: true })
  assert.equal(await (await worker.fetch(new Request(appJs))).text(), 'export {}')
  assert.equal(worker.stored.size, 0)
})

const build = { revision: 'same-build', entry: 'assets/web-aBcD_123.js', assets: ['assets/web-aBcD_123.js'] }
const startupPage = (revision) => new Response(`<meta name="rma-ui-build" content="${revision}"><script src="/app/${build.entry}"></script>`, {
  headers: { 'Content-Type': 'text/html' },
})
const navigation = (url, cache = 'default') => {
  const request = new Request(url, { cache })
  Object.defineProperty(request, 'mode', { value: 'navigate' })
  return request
}

test('warm builds serve the complete clean startup document, without touching callbacks or explicit reloads', async () => {
  let online = true
  const worker = setup((url) => {
    if (!online) throw new Error('offline')
    return url === scope ? startupPage(build.revision) : javascript()
  }, { build })
  await worker.install()
  online = false
  assert.ok((await worker.fetch(navigation(scope))).ok)
  assert.ok((await worker.fetch(new Request(appJs))).ok)
  assert.equal(await worker.fetch(navigation(scope + '?code=fixture')), undefined)
  assert.equal(await worker.fetch(navigation(scope, 'reload')), undefined)
})

test('an outdated document or failed dependency cannot be installed as the startup document', async () => {
  for (const network of [
    (url) => url === scope ? startupPage('different-build') : javascript(),
    (url) => url === scope ? startupPage(build.revision) : new Response('not found', { status: 404 }),
  ]) {
    const worker = setup(network, { build })
    await worker.install()
    assert.ok(!worker.stored.has(scope))
  }
})

test('old assets are evicted as successive builds fill the cache', async () => {
  const worker = setup()
  await worker.fetch(new Request(appJs))
  for (let i = 0; i < 160; i++) {
    await worker.fetch(new Request(`${scope}assets/web-${String(i).padStart(8, '0')}.js`))
  }
  assert.equal(worker.stored.size, 160)
  assert.equal(worker.stored.has(appJs), false)
})
