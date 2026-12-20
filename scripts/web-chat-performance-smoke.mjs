import assert from 'node:assert/strict'
import { mkdir, writeFile } from 'node:fs/promises'
import { join } from 'node:path'

// Run against `npm run dev` and an isolated Chromium DevTools port. Set
// OPENREMOTE_WEB_PREVIEW_URL for checks against `npm run preview:web` as well.
const cdp = process.env.OPENREMOTE_CDP_URL ?? 'http://127.0.0.1:9444'
const ui = process.env.OPENREMOTE_UI_URL ?? 'http://127.0.0.1:5175'
const preview = process.env.OPENREMOTE_WEB_PREVIEW_URL
const captures = process.env.OPENREMOTE_STARTUP_CAPTURE_DIR
const target = await (await fetch(`${cdp}/json/new?about:blank`, { method: 'PUT' })).json()
const ws = new WebSocket(target.webSocketDebuggerUrl)
await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = reject })
let seq = 0
const pending = new Map()
ws.onmessage = ({ data }) => {
  const message = JSON.parse(data)
  pending.get(message.id)?.(message)
}
const send = (method, params = {}) => new Promise((resolve, reject) => {
  const id = ++seq
  const timer = setTimeout(() => { pending.delete(id); reject(new Error(`CDP timeout: ${method}`)) }, 5000)
  pending.set(id, (message) => {
    pending.delete(id)
    clearTimeout(timer)
    if (message.error) reject(new Error(message.error.message))
    else resolve(message.result)
  })
  ws.send(JSON.stringify({ id, method, params }))
})
const evaluate = async (expression) => {
  const result = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true })
  if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text)
  return result.result.value
}
const waitFor = async (expression, description, attempts = 100) => {
  for (let i = 0; i < attempts; i++) {
    if (await evaluate(`(async () => Boolean(await (${expression})))()`)) return
    await new Promise((resolve) => setTimeout(resolve, 25))
  }
  assert.fail(`${description}; state: ${await evaluate('document.body.innerText.slice(0, 350)')}`)
}

async function capture(name) {
  if (!captures) return
  await mkdir(captures, { recursive: true })
  const { data } = await send('Page.captureScreenshot', { format: 'png' })
  await writeFile(join(captures, name + '.png'), Buffer.from(data, 'base64'))
}

try {
  await send('Page.enable')
  await send('Network.enable')
  await send('Network.setCacheDisabled', { cacheDisabled: true })
  for (const mode of ['warm', 'in-flight']) {
    await send('Page.navigate', { url: `${ui}/scripts/fixtures/web-chat-performance.html?case=${mode}` })
    await waitFor(`location.search === '?case=${mode}' && window.fixture?.reads().length === 1 && consoleState.sessions.length`, 'summary should warm the first page')
    if (mode === 'warm') {
      await evaluate('fixture.firstPage()')
      await waitFor('consoleState.sessions[0].title === "Fixture chat"', 'the first page should hydrate the summary')
    } else {
      await waitFor('fixture.summaryReads() >= 2 || (fixture.catchUp(), false)', 'refreshing the chat list must not wait for the pending preload')
      assert.deepEqual(await evaluate('fixture.reads()'), [0], 'do not start a second preload batch')
    }
    await evaluate('fixture.open()')
    await waitFor('Boolean(consoleState.chats["fixture-chat"])', 'chat should open')
    if (mode === 'in-flight') await evaluate('fixture.firstPage()')

    await waitFor('fixture.reads().length >= 2', 'opening should start the next range')
    assert.deepEqual(await evaluate('fixture.reads()'), [0, 2], `${mode}: reuse the original first page`)
    // The continuation has not answered yet. It must not hold the first paint.
    await waitFor('document.querySelector("output").textContent === "First page"', `${mode}: render the first page without waiting for the rest`)
    await evaluate('fixture.send()')
    assert.deepEqual(await evaluate('fixture.reads()'), [0, 2], 'no overlapping read after sending')
    await evaluate('fixture.nextPage()')
    await waitFor('document.querySelector("output").textContent === "First page | Next page"', `${mode}: append the next page once`)
    await waitFor('fixture.reads().join(",") === "0,2,3"', 'a send during a read must trigger a follow-up without a timer')
    await evaluate('fixture.freshPage()')
    await waitFor('document.querySelector("output").textContent === "First page | Next page | After send"', 'render the update after sending')
    console.log(`PASS ${mode}: reused the first range and rendered it before continuation`)
  }
  console.log('PASS send during a read: immediate single follow-up, no polling timer needed')

  // Hold the desktop JS entry so this checks the first HTML paint, not a
  // React timer that could start after the real launch has already finished.
  await send('Page.addScriptToEvaluateOnNewDocument', { source: `
    if (location.search === '?desktop-startup') {
      new MutationObserver(records => {
        for (const record of records) {
          if (record.attributeName === 'data-expanded' && record.target.id === 'ui-recovery') {
            window.expandedAt = performance.now()
          }
        }
      }).observe(document, { subtree: true, attributes: true })
    }` })
  await send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false })
  await send('Network.setBlockedURLs', { urls: [`${ui}/src/main.jsx*`] })
  await send('Page.navigate', { url: `${ui}/?desktop-startup` })
  await waitFor('location.search === "?desktop-startup" && document.querySelector("#ui-recovery .boot-ring")?.getBoundingClientRect().width > 0', 'desktop starts with the current loader')
  await waitFor('window.expandedAt && document.querySelector("#ui-recovery .startup-workspace").getBoundingClientRect().width > 0', 'desktop reveals the workspace if still starting')
  const expandedAt = await evaluate('window.expandedAt')
  assert.ok(expandedAt >= 745 && expandedAt < 1100, `desktop skeleton appeared at ${expandedAt}ms`)
  assert.equal(await evaluate('document.querySelector("#ui-recovery .boot-ring").getBoundingClientRect().width'), 0)
  await capture('desktop-after-750ms')
  await send('Network.setBlockedURLs', { urls: [] })
  console.log(`PASS desktop startup: existing loader then full workspace at ${Math.round(expandedAt)}ms`)

  if (preview) {
    const url = new URL('/app/', preview)
    await send('Page.addScriptToEvaluateOnNewDocument', { source: `(${function installFixture() {
      const signedIn = new URLSearchParams(location.search).has('signed-in')
      const machine = { id: 'fixture-machine', name: 'Fixture machine', kind: 'machine', online: true }
      const configure = (key, value) => signedIn
        ? localStorage.setItem(`openremote-web-${key}`, JSON.stringify(value))
        : localStorage.removeItem(`openremote-web-${key}`)
      configure('tokens', { access: 'fixture-access' })
      localStorage.removeItem('openremote-web-device')
      window.__OPENREMOTE_CLOUD__ = { api: `${location.origin}/fixture` }
      const fetch = window.fetch
      const gates = {}
      const replies = new Map()
      const pending = new Map()
      const held = (path) => {
        if (replies.has(path)) return Response.json(replies.get(path))
        if (!pending.has(path)) pending.set(path, [])
        gates[path] ??= (data) => {
          replies.set(path, data)
          for (const finish of pending.get(path)) finish(Response.json(data))
          pending.delete(path)
        }
        return new Promise((resolve) => pending.get(path).push(resolve))
      }
      window.release = gates
      window.fetch = (url, init) => url === `${location.origin}/fixture/devices` ? held('device-registry') : fetch(url, init)
      window.__OPENREMOTE_PEER__ = {
        ensureDevice: async () => ({ id: 'fixture-browser' }),
        fetchFor: () => async (url) => {
          const { pathname, searchParams } = new URL(url)
          if (pathname.startsWith('/sync/sessions/')) {
            return searchParams.get('from') === '0' ? held('chat-page') : Response.json({ events: [], head: 2 })
          }
          return ['/capabilities', '/projects', '/sync/summary'].includes(pathname)
            ? held(pathname) : Response.json([])
        },
      }
    }})()` })

    await send('Network.setBlockedURLs', { urls: [`${url.href}assets/web-*.js`] })
    await send('Page.navigate', { url: `${url.href}?signed-in=first-paint` })
    await waitFor('location.search === "?signed-in=first-paint" && document.querySelector("#ui-recovery .startup-composer")?.getBoundingClientRect().width > 0', 'full web workspace paints with JavaScript held')
    assert.ok(await evaluate('!document.querySelector("#root").hasChildNodes() && !document.querySelector("[data-startup-draft]").readOnly'))
    await capture('web-first-paint')
    await send('Network.setBlockedURLs', { urls: [] })

    await send('Page.navigate', { url: url.href })
    await waitFor('document.querySelector(".web-signin-primary")', 'sign in should render without the workspace bundle')
    assert.ok(await evaluate('Boolean(window.__OPENREMOTE_PEER__)'), 'preview fixture was installed before entry')
    const assets = String.raw`performance.getEntriesByType('resource').filter(({ name }) => /\/WebShell-[^/]+\.(css|js)$/.test(name)).length`
    assert.equal(await evaluate(assets), 0, 'signed-out entry should not fetch workspace code or CSS')
    console.log('PASS built signed-out entry: workspace assets are off the page critical path')

    await waitFor('navigator.serviceWorker.controller', 'the service worker should control the console', 600)
    await waitFor(`caches.match(${JSON.stringify(url.href)}, { ignoreVary: true })`, 'the versioned startup document and its assets are precached', 350)
    const uiScript = 'document.querySelector("script[type=module][src]").src'
    const uiFile = await evaluate(uiScript)
    assert.ok(await evaluate(`fetch(${JSON.stringify(uiFile)}).then((response) => response.ok)`))
    await waitFor(`caches.match(${JSON.stringify(uiFile)})`, 'the fingerprinted script should reach Cache Storage')
    await send('Network.emulateNetworkConditions', { offline: true, latency: 0, downloadThroughput: -1, uploadThroughput: -1 })
    try {
      assert.ok(await evaluate(`fetch(${JSON.stringify(uiFile)}).then((response) => response.ok)`), 'cached UI asset works with no network')
      assert.equal(await evaluate('fetch("./?fresh=1").then(() => true, () => false)'), false, 'query routes stay on the network')
      await send('Network.setCacheDisabled', { cacheDisabled: false })
      const navigation = await send('Page.navigate', { url: url.href })
      assert.ok(!navigation.errorText, navigation.errorText)
      await waitFor('document.querySelector(".web-signin-primary") && performance.getEntriesByType("navigation")[0]?.workerStart > 0', 'clean offline navigation opens the cached public shell')
    } finally {
      await send('Network.emulateNetworkConditions', { offline: false, latency: 0, downloadThroughput: -1, uploadThroughput: -1 })
      await send('Network.setCacheDisabled', { cacheDisabled: true })
    }
    console.log('PASS built browser cache: offline navigation serves the public workspace shell, not query routes')

    for (const [width, height] of [[1280, 800], [390, 844], [390, 320]]) {
      // Compare layout geometry, not an in-flight entrance animation.
      await send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'reduce' }] })
      await send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false })
      await send('Page.navigate', { url: `${url.href}?signed-in=${width}x${height}` })
      await waitFor(`location.search === '?signed-in=${width}x${height}' && window.release?.['device-registry'] && document.querySelector('.web-boot-title')`, 'workspace should open the link and preload its code', 180)
      assert.equal(await evaluate(assets), 2, 'returning account loads the workspace code and CSS')
      const anchor = 'Array.from(document.querySelectorAll(".startup-heading, .startup-composer, .startup-brand"), (node) => node.getBoundingClientRect().toJSON())'
      const before = await evaluate(anchor)
      assert.ok(before.every((item) => item.width > 0 && item.height > 0), 'entire workspace stays visible while React connects')
      await waitFor('document.querySelector(\'.startup-action-row[data-visible="true"]\')', 'show delayed recovery', 300)
      assert.deepEqual(await evaluate(anchor), before, `${width}×${height}: delayed actions do not shift the mark or heading`)

      const bootComposer = await evaluate('document.querySelector(".startup-composer").getBoundingClientRect().toJSON()')
      const headlineTop = (selector) => evaluate(`(() => { const range = document.createRange(); range.selectNodeContents(document.querySelector(${JSON.stringify(selector)})); return range.getBoundingClientRect().top })()`)
      const bootHeadline = await headlineTop('.startup-heading')
      await evaluate(`(() => {
        const field = document.querySelector('[data-startup-draft]')
        field.focus()
        field.value = 'A draft written while connecting'
        field.dispatchEvent(new Event('input', { bubbles: true }))
        field.setSelectionRange(2, 8)
      })()`)
      await capture(`web-startup-${width}x${height}`)
      await evaluate(`release['device-registry']({ devices: [{ id: 'fixture-machine', name: 'Fixture machine', kind: 'machine', online: true }] })`)
      await waitFor('release["/capabilities"]', 'the composer checks the linked device')
      await evaluate('release["/capabilities"]({ harnesses: [{ id: "claude", name: "Claude Code", available: true, enabled: true, signed_in: true }] })')
      await waitFor('document.querySelector(".web-shell--ready")', 'open before projects and history answer')
      await waitFor('document.querySelector(".newchat textarea")', 'the workspace composer is available')
      await waitFor('document.querySelector(".newchat textarea").value === "A draft written while connecting" && document.activeElement === document.querySelector(".newchat textarea")', 'early draft and focus survive the handoff')
      assert.deepEqual(await evaluate('[document.activeElement.selectionStart, document.activeElement.selectionEnd]'), [2, 8])
      const liveComposer = await evaluate('document.querySelector(".newchat .nc-box").getBoundingClientRect().toJSON()')
      await capture(`web-ready-${width}x${height}`)
      assert.ok(Math.abs(bootComposer.width - liveComposer.width) < 3, `composer width: ${bootComposer.width} -> ${liveComposer.width}`)
      const liveHeadline = await headlineTop('.nc-greeting')
      assert.ok(Number.isFinite(bootHeadline) && Number.isFinite(liveHeadline), 'both startup and live headings render')
      assert.ok(await evaluate('Boolean(document.querySelector(\'[data-skeleton="projects"]\'))'), 'projects show a skeleton while pending')
      assert.ok(await evaluate('Boolean(document.querySelector(\'[data-skeleton="chats"]\'))'), 'history shows a skeleton while pending')
      await evaluate('document.fonts.ready.then(() => true)')
      const composerAnchor = 'Array.from(document.querySelectorAll(".nc-greeting, .newchat textarea, .nc-send"), (node) => node.getBoundingClientRect().toJSON())'
      const composerBefore = await evaluate(composerAnchor)
      const chatListAnchor = 'document.querySelector(".sb-chats-title").getBoundingClientRect().toJSON()'
      const beforeProjects = await evaluate(chatListAnchor)
      await evaluate(`release['/projects']([])`)
      await waitFor('!document.querySelector(\'[data-skeleton="projects"]\')', 'the project placeholder clears on an empty response')
      assert.deepEqual(await evaluate(chatListAnchor), beforeProjects, 'the empty project response does not move the Chats heading')
      await evaluate(`window.fixtureChat = { id: 'fixture-chat', harness: 'claude', executor: 'fixture-machine', status: 'idle', title: 'Fixture chat' };
        release['/sync/summary']({ sessions: [{ ...fixtureChat, head: 2 }] })`)
      await waitFor('!document.querySelector(\'[data-skeleton="projects"], [data-skeleton="chats"]\')', 'sidebar placeholders clear when the lists answer')
      assert.deepEqual(await evaluate(composerAnchor), composerBefore, `${width}×${height}: background lists do not move the composer`)
      assert.ok(await evaluate('Boolean(document.querySelector(".web-shell--ready"))'))

      if (width < 600) await evaluate('document.querySelector(\'button[aria-label="Expand the sidebar"]\')?.click()')
      await waitFor('document.querySelector(".chat-row") && release["chat-page"]', 'the chat can open before its transcript answers')
      await evaluate('document.querySelector(".chat-row").click()')
      await waitFor('!document.querySelector(".app-frame.drawer-open")', 'the chat takes over the viewport')
      await waitFor('document.querySelector(\'[data-skeleton="chat"]\')', 'pending history is represented by a chat skeleton')
      assert.equal(await evaluate('document.querySelector(\'[data-skeleton="chat"]\').querySelectorAll("button, textarea, a, [tabindex]").length'), 0)
      const chatAnchor = `Array.from(document.querySelectorAll('.chatview .ch, .chatview .cv-box'), (node) => {
        const { x, width, bottom, top } = node.getBoundingClientRect(); return [x, width, node.classList.contains('ch') ? top : bottom]
      })`
      // Let the existing pane navigation transition finish before comparing layouts.
      await evaluate('Promise.all(document.getAnimations().filter(a => a.effect?.target?.matches(".pane-switch, .app-sheet")).map(a => a.finished.catch(() => {}))).then(() => true)')
      const pendingChatAnchor = await evaluate(chatAnchor)
      await evaluate(`release['chat-page']({ head: 2, events: [
        { seq: 0, type: 'session.created', session: fixtureChat },
        { seq: 1, type: 'message.added', message: { id: 'fixture-message', role: 'assistant', text: 'Fixture reply' } },
      ] })`)
      await waitFor('document.querySelector(".cv-thread")?.textContent.includes("Fixture reply")', 'transcript replaces the skeleton')
      const readyChatAnchor = await evaluate(chatAnchor)
      assert.equal(readyChatAnchor.length, 2)
      for (const [i, rect] of pendingChatAnchor.entries()) {
        assert.ok(rect.every((value, j) => Math.abs(value - readyChatAnchor[i][j]) <= 2), `${width}×${height}: chat anchors ${JSON.stringify(pendingChatAnchor)} -> ${JSON.stringify(readyChatAnchor)}`)
      }
      console.log(`PASS built skeletons (${width}×${height}): sidebar and chat reveal without shifting workspace anchors`)
    }
  }
} finally {
  await send('Target.closeTarget', { targetId: target.id }).catch(() => {})
  ws.close()
}
