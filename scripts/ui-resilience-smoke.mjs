// Real desktop and web entry points, with an isolated Chromium profile and
// a fixture daemon. Run: node scripts/ui-resilience-smoke.mjs <browser exe>
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { mkdtemp, readFile, realpath, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import react from '@vitejs/plugin-react'
import { createServer, searchForWorkspaceRoot } from 'vite'
import { featureViews } from '../vite.features.js'
import { workspaceBoot } from '../vite.workspace-boot.js'
import { createMockBackend, harnesses } from './mock-preview/backend.mjs'

const browserBin = process.argv[2]
assert.ok(browserBin, 'Pass the path to Chrome, Chromium or Edge')

async function until(check, label, timeout = 10000) {
  const deadline = Date.now() + timeout
  for (;;) {
    const result = await check()
    if (result) return result
    assert.ok(Date.now() < deadline, label)
    await sleep(50)
  }
}

const backend = createMockBackend()
let daemonMode = 'healthy'
let badReads = 0
let bundleUnavailable = false
let phoneProjects = null
let decisionReads = 0
let refuseAnswerOnce = false
let refuseDismissOnce = false
let refuseQueueEditOnce = false
let questionDraftPosts = 0
let questionAnswerPosts = 0
let turnStops = 0
let appsFixture = false
let delayedAppUsage = false
const server = await createServer({
  configFile: false,
  plugins: [{
    name: 'resilience-fixture',
    enforce: 'pre',
    configureServer(vite) {
      vite.middlewares.use((req, res, next) => {
        if (bundleUnavailable && /^\/src\/(web-)?main\.jsx(?:\?|$)/.test(req.url)) {
          res.writeHead(503)
          return res.end()
        }
        if (req.url === '/__fixture-web/devices') {
          res.writeHead(200, { 'Content-Type': 'application/json' })
          return res.end(JSON.stringify({
            // An empty account shows the device-link prompt, not NewChat.
            devices: [
              { id: 'fixture-machine', name: 'Fixture computer', kind: 'machine', online: true },
              { id: 'fixture-browser', name: 'Current browser', kind: 'web', platform: 'web', online: true },
              ...[1, 2, 3].map((n) => ({ id: `other-browser-${n}`, name: `Older browser ${n}`, kind: 'web', platform: 'web', online: false })),
            ],
            account: { id: 'fixture' },
          }))
        }
        if (req.url === '/__fixture-web/prefs') {
          res.writeHead(200, { 'Content-Type': 'application/json' })
          return res.end(JSON.stringify({ auto_update: true, privacy_mode: 'e2ee' }))
        }
        if (!req.url.startsWith('/__fixture/')) return next()
        req.url = req.url.slice('/__fixture'.length)
        if (appsFixture) {
          const json = (body, status = 200) => {
            res.writeHead(status, { 'Content-Type': 'application/json' })
            res.end(JSON.stringify(body))
          }
          if (req.url === '/machines') {
            return json([{
              machine: { id: 'preview-desktop', this_machine: true },
              harnesses: [
                // Only Codex keeps its accounts here, so the other Apps show the page without them.
                ...harnesses.map(app => ({ ...app, app_accounts: app.id === 'codex' ? app.app_accounts : undefined, update_command: 'fixture-update', signed_in: !['grok', 'pi'].includes(app.id) })),
                ...[['kilo', 'Kilo Code'], ['freehand', 'Freehand'], ['sample', 'Sample']].map(([id, name]) => ({
                  id, name, available: id !== 'freehand', enabled: true,
                })),
              ],
              installable: [{ harness_id: 'freehand', command: 'fixture-install' }],
            }])
          }
          if (req.url === '/harnesses/codex/accounts' && req.method === 'GET') {
            return json({ accounts: [{ id: 'work', label: 'Work', status: 'ready' }] })
          }
          if (req.url === '/harnesses/updates/check' && req.method === 'POST') {
            return json({ error: 'Fixture update check did not reach this machine' }, 503)
          }
          if (req.url === '/app-usage' && delayedAppUsage) {
            const timer = setTimeout(() => json({ accounts: [{ app: 'claude', plan: 'Team', windows: [], status: 'rate_limited' }] }), 1400)
            res.once('close', () => clearTimeout(timer))
            return
          }
        }
        if (req.method === 'POST' && req.url === '/sessions/design-review/interrupt') turnStops++
        if (req.method === 'POST' && /\/sessions\/design-review\/(prompts|queue|steer)$/.test(req.url)) {
          questionDraftPosts += 1
        }
        if (refuseDismissOnce && req.method === 'POST' && req.url === '/sessions/design-review/steer') {
          refuseDismissOnce = false
          res.writeHead(409, { 'Content-Type': 'application/json' })
          return res.end('{"error":"Fixture could not dismiss the question"}')
        }
        if (req.method === 'GET' && /\/decisions$/.test(req.url)) decisionReads += 1
        const answeringQuestion = req.method === 'POST' && req.url === '/decisions/preview-question/answer'
        if (answeringQuestion) questionAnswerPosts += 1
        if (refuseAnswerOnce && answeringQuestion) {
          refuseAnswerOnce = false
          res.writeHead(409, { 'Content-Type': 'application/json' })
          return res.end('{"error":"Fixture answer did not reach the App"}')
        }
        if (refuseQueueEditOnce && req.method === 'POST' && req.url === '/sessions/design-review/queue/preview-queue/remove') {
          refuseQueueEditOnce = false
          res.writeHead(409, { 'Content-Type': 'application/json' })
          return res.end('{"error":"Fixture queued message was not removed"}')
        }
        if (phoneProjects && req.method === 'GET') {
          const json = (body, status = 200) => {
            res.writeHead(status, { 'Content-Type': 'application/json' })
            res.end(JSON.stringify(body))
          }
          const phone = { id: 'phone', kind: 'desktop', platform: 'android', online: true }
          const computers = ['desktop', 'laptop', 'workstation'].map(id => ({
            id, name: id.toUpperCase(), kind: 'machine', platform: 'windows', online: true,
          }))
          const chat = { harness: 'codex', status: 'idle', workspace: '/test/Shared Project' }
          switch (req.url) {
            case '/cloud': return json({ state: 'online', device: phone, account: { id: 'fixture' } })
            case '/cloud/devices': return json({ devices: [phone, ...computers] })
            case '/sessions': return json([
              ...computers.map(({ id }) => ({ ...chat, id, executor: id, title: id + ' project chat' })),
              ...Array.from({ length: 20 }, (_, i) => ({
                ...chat, id: 'flat-' + i, executor: computers[i % 3].id, workspace: null, title: 'Unfiled chat ' + i,
              })),
              { ...chat, id: 'private', title: 'Private chat should not appear' },
            ])
            case '/projects': return json([])
            case '/devices/desktop/projects':
            case '/devices/laptop/projects':
            case '/devices/workstation/projects':
              if (req.url.includes('/laptop/') && phoneProjects === 'failed') {
                return json({ error: 'Peer temporarily unavailable' }, 503)
              }
              return json([{ id: 'shared', folders: [chat.workspace] }])
          }
        }
        if (daemonMode === 'down') {
          res.writeHead(503, { 'Content-Type': 'application/json' })
          return res.end('{"error":"Fixture daemon stopped"}')
        }
        if (daemonMode === 'malformed' && req.url === '/sessions') {
          badReads += 1
          res.writeHead(200, { 'Content-Type': 'application/json' })
          return res.end('{"sessions":[]}')
        }
        return backend.handle(req, res)
      })
    },
    transformIndexHtml: {
      order: 'pre',
      handler(html, { path }) {
        if (path === '/web.html') return html
        return [{
          tag: 'script', attrs: { type: 'module' }, injectTo: 'head-prepend', children: `
            import { mockIPC, mockWindows } from '@tauri-apps/api/mocks'
            mockWindows('main')
            localStorage.setItem('openremote-onboarded', '1')
            const ready = { url: location.origin + '/__fixture', token: 'fixture-only' }
            mockIPC((cmd, args) => {
              if (cmd === 'browser_open_external') (window.fixtureLinks ??= []).push(args.url)
              if (cmd === 'daemon_info') return ready
              if (cmd === 'browser_features') return {}
              return null
            }, { shouldMockEvents: true })
            window.fixtureDaemon = async payload => {
              const { emit } = await import('@tauri-apps/api/event')
              await emit('daemon:status', payload)
            }
          `,
        }]
      },
    },
    // Deliberately crash a shell outside its pane guards. There is no fault
    // switch in either shipped entry point.
    transform(source, id) {
      if (id.endsWith('/src/Sidebar.jsx')) {
        const row = '  const renderChatItem = (row, workerCount, open, group) => ('
        assert.ok(source.includes(row), 'the sidebar draws its rows where the fault goes in')
        return source.replace(
          row,
          row +
          "new URLSearchParams(location.search).has('rowFault') && row.id === 'design-review'" +
          " ? (() => { throw new Error('Fixture row render failed') })() :"
        )
      }
      if (id.endsWith('/ChatView.jsx')) {
        return source.replace('  const drawRailItem = (item) => {', '  const drawRailItem = (item) => {' +
          "if (new URLSearchParams(location.search).has('messageFault') && item.kind === 'message' && item.role === 'user')" +
          " throw new Error('Fixture message render failed');")
      }
      if (id.endsWith('/ContextRing.jsx')) {
        // The test replaces the component import, not its inputs.
        return "export default function ContextRing() { if (new URLSearchParams(location.search).has('composerFault')) { window.fixtureWidgetFailed = true; throw new Error('Fixture composer widget failed') }; return null }"
      }
      if (id.endsWith('/src/NewChat.jsx')) {
        return source.replace('export default function NewChat(', 'function NewChat(') + `
          export default function FixtureChat(props) {
            if (location.hash === '#fixture-pane-crash') throw new Error('Fixture pane render failed')
            return <NewChat {...props} />
          }
        `
      }
      const pattern = id.endsWith('/App.jsx') ? /export default function App\([^)]*\)\s*\{/
        : id.endsWith('/web-main.jsx') ? /function WebRoot\([^)]*\)\s*\{/ : null
      if (!pattern) return
      const match = source.match(pattern)
      assert.ok(match, `Expected shell entry signature in ${id}`)
      let faults = '\nif (location.hash === "#fixture-crash") { window.fixtureCrashed = true; throw new Error("Fixture shell render failed") }'
      if (id.endsWith('/web-main.jsx')) {
        faults += `
          if (location.hash === '#fixture-pane-crash' || location.hash === '#fixture-settings') {
            const fixtureTokens = { access: 'fixture-web-token', expiresAt: Date.now() + 3600_000 }
            try { localStorage.setItem('openremote-web-tokens', JSON.stringify(fixtureTokens)) } catch {}
            const fixturePeer = {
              ensureDevice: async () => ({ id: 'fixture-browser', name: 'RMA Web' }),
              knowDevices: () => {},
              fetchFor: () => (url, init) => {
                const { pathname, search } = new URL(url)
                return fetch(location.origin + '/__fixture' + pathname + search, init)
              },
              close: () => {},
            }
            const fixtureTarget = { api: location.origin + '/__fixture-web', issuer: location.origin + '/__fixture-web' }
            return <WebShell machine={null} peer={fixturePeer} tokens={fixtureTokens} target={fixtureTarget} />
          }
        `
      }
      if (id.endsWith('/src/App.jsx')) {
        source += "\nimport ChatPreviewFixture from '/scripts/chat-preview-fixture.jsx'\n"
        faults += "\nif (location.hash === '#fixture-media') return <ChatPreviewFixture />\n"
      }
      return source.replace(pattern, match[0] + faults)
    },
  }, workspaceBoot(), featureViews(), react()],
  optimizeDeps: { entries: ['index.html', 'web.html'], include: ['@tauri-apps/api/mocks'] },
  server: {
    host: '127.0.0.1', port: 0, hmr: false, watch: null, forwardConsole: false,
    // Worktrees may share dependencies through a junction. Keep screenshots on the actual app fonts.
    fs: { allow: [searchForWorkspaceRoot(process.cwd()), await realpath('node_modules/@fontsource')] },
  },
})
await server.listen()
const origin = `http://127.0.0.1:${server.httpServer.address().port}`
const profile = await mkdtemp(join(tmpdir(), 'openremote-ui-resilience-'))
const browser = spawn(browserBin, [
  '--headless', '--disable-gpu', '--disable-background-networking', '--disable-extensions', '--no-proxy-server',
  // Linux headless Chromium may have no pointer. Start with a mouse (hover=2, fine pointer=4);
  // the sidebar check explicitly switches to touch to cover the other layout.
  '--blink-settings=availableHoverTypes=2,primaryHoverType=2,availablePointerTypes=4,primaryPointerType=4',
  // Every page here comes from one address, and a page kept for Back holds its open
  // streams. Six of those use up the browser's connections and the next page never loads.
  '--disable-features=BackForwardCache',
  '--no-first-run', '--no-default-browser-check', '--remote-debugging-port=0',
  `--user-data-dir=${profile}`, 'about:blank',
], { stdio: 'ignore' })
const browserClosed = new Promise((resolve) => browser.once('close', resolve))
let launchError
browser.on('error', (error) => { launchError = error })
let ws

try {
  const port = await until(async () => {
    if (launchError) throw launchError
    try { return (await readFile(join(profile, 'DevToolsActivePort'), 'utf8')).split(/\r?\n/)[0] }
    catch { return null }
  }, 'Chromium did not start', 30000)
  const page = await fetch(`http://127.0.0.1:${port}/json/new?about:blank`, { method: 'PUT' }).then((r) => r.json())
  ws = new WebSocket(page.webSocketDebuggerUrl)
  await new Promise((resolve, reject) => {
    ws.onopen = resolve
    ws.onerror = reject
  })
  let seq = 0
  const pending = new Map()
  ws.onmessage = ({ data }) => {
    const { id, result, error } = JSON.parse(data)
    if (!pending.has(id)) return
    const finish = pending.get(id)
    pending.delete(id)
    finish(result, error)
  }
  const send = (method, params = {}) => new Promise((resolve, reject) => {
    const id = ++seq
    const timer = setTimeout(() => {
      pending.delete(id)
      reject(new Error(`DevTools timeout: ${method}`))
    }, 10000)
    pending.set(id, (result, error) => {
      clearTimeout(timer)
      if (error) reject(new Error(error.message))
      else resolve(result)
    })
    ws.send(JSON.stringify({ id, method, params }))
  })
  const evalPage = async (expression) => {
    const { result, exceptionDetails } = await send('Runtime.evaluate', {
      expression, returnByValue: true, awaitPromise: true,
    })
    assert.ok(!exceptionDetails, result.description ?? 'Browser evaluation failed')
    return result.value
  }
  const visible = (selector) =>
    `Boolean(document.querySelector(${JSON.stringify(selector)})?.getClientRects().length)`
  const wait = (expression, label = expression) => until(() => evalPage(expression), label)
  // A window or a phone page has stopped moving, so it can be measured.
  const settled = (selector) => wait(`document.getAnimations().every((a) =>
    a.playState === 'finished' || !a.effect?.target?.contains(document.querySelector(${JSON.stringify(selector)})))`, `${selector} at rest`)
  let nav = 0
  const navigate = async (path, hash = '', extra = '') => {
    const search = `?fixture=${++nav}${extra}`
    const url = `${origin}${path}${search}${hash}`
    const response = await fetch(url)
    assert.match(response.headers.get('content-type') ?? '', /text\/html/, `Fixture URL returned HTTP ${response.status}`)
    await response.body?.cancel()
    // A page that has just changed width gives back its history entries, and
    // that step back lands late. Leave the page first, so it cannot replace
    // the one loaded here.
    await send('Page.navigate', { url: 'about:blank' })
    await wait("location.href === 'about:blank'")
    await send('Page.resetNavigationHistory')
    const { errorText } = await send('Page.navigate', { url })
    assert.ok(!errorText, errorText)
    await wait(`location.search === ${JSON.stringify(search)} && document.getElementById('root') !== null`)
  }
  const recoveryLink = '#ui-recovery [data-startup-reload]'
  const recovery = visible(recoveryLink)
  const workspace = `${visible('.titlebar')} && ${visible('.sidebar')} && ${visible('main.main')}`
  const check = async (label, run) => {
    if (process.env.OPENREMOTE_UI_SMOKE_FILTER && !label.includes(process.env.OPENREMOTE_UI_SMOKE_FILTER)) return
    try { await run(); console.log('PASS', label) }
    catch (error) {
      // Which line gave up: many checks in one ask the same kind of question.
      const lines = [...(error.stack ?? '').matchAll(/ui-resilience-smoke\.mjs:(\d+)/g)].map(([, line]) => line)
      console.error('FAIL', label, `(lines ${lines.join(', ')})`, error.message)
      process.exitCode = 1
    }
  }

  await check('chat links, hidden pictures and preview dismissal', async () => {
    const click = selector => evalPage(`document.querySelector(${JSON.stringify(selector)}).click()`)
    for (const [width, height] of [[1280, 800], [390, 730]]) {
      await send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false })
      await navigate('/', '#fixture-media')
      await wait(visible('.cm-tile-more'))
      await wait(`[...document.querySelectorAll('.cm-tile img')].filter(img => {
        const { width, height } = img.getBoundingClientRect()
        return img.naturalHeight && height > 0 && Math.abs(width - height * img.naturalWidth / img.naturalHeight) < 1
      }).length === 6`, 'portrait and landscape previews fit the whole picture before opening')
      // Tauri's shell script consumes _blank clicks at body, before the document listener.
      await evalPage(`document.body.addEventListener('click', e => {
        if (e.target.closest('a')?.target === '_blank') e.preventDefault()
      })`)
      await click('.md-link')
      await wait('window.fixtureLinks?.length')
      assert.deepEqual(await evalPage('window.fixtureLinks'), ['https://example.org/page?q=1#section'])
      assert.equal(await evalPage("document.querySelector('.cm-tile-more').textContent"), '+7')
      await click('.cm-tile-more')
      await wait("document.querySelectorAll('.cm-tile').length === 13")
      await click('[aria-label="Open Shot 13"]')
      await wait("document.querySelector('.cm-viewer img')?.naturalWidth === 90")
      await settled('.cm-viewer')
      await click('.cm-viewer img')
      await click('.cm-viewer [aria-label="Previous"]')
      await wait("document.querySelector('.cm-viewer img[alt=\"Shot 12\"]')?.naturalWidth === 90")
      await evalPage(`(() => {
        const { left, top } = document.querySelector('.cm-viewer img').getBoundingClientRect()
        document.elementFromPoint(left - 2, top + 20).click()
      })()`)
      await wait("!document.querySelector('.cm-viewer')")
      await click('.ca-thumb')
      await wait(visible('.cm-viewer img'))
      await click('.cm-viewer [aria-label="Close"]')
      await wait("!document.querySelector('.cm-viewer')")
      assert.ok(await evalPage(visible('.ca-thumb')), 'previewing keeps the draft attachment')
    }
    await send('Emulation.clearDeviceMetricsOverride')
  })

  await check('a click from the model picker into the composer keeps the caret after the menu fades', async () => {
    await send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false })
    await navigate('/', '#new')
    const model = "document.querySelector('.nc-foot [data-picker=model]')"
    const field = "document.querySelector('.nc-foot textarea')"
    await wait(visible('.nc-foot [data-picker=model]'))
    await settled('.nc-foot')
    // Programmatic clicks alone would leave the caret in the textarea and hide the bug.
    await evalPage(`${model}.focus(); ${model}.click()`)
    await wait(visible('.nc-menu'))
    await settled('.nc-menu')
    const point = await evalPage(`(() => {
      const field = ${field}
      const box = field.getBoundingClientRect()
      const y = box.top + box.height / 2
      for (let x = box.left + 8; x < box.right; x += 20) {
        if (document.elementFromPoint(x, y) === field) return { x, y }
      }
    })()`)
    assert.ok(point, 'part of the field stays visible with the picker open')
    for (const type of ['mousePressed', 'mouseReleased']) {
      await send('Input.dispatchMouseEvent', { type, ...point, button: 'left', clickCount: 1 })
    }
    await wait("!document.querySelector('.nc-menu')")
    assert.equal(await evalPage(`document.activeElement === ${field}`), true)
    await send('Input.insertText', { text: 'typing' })
    assert.equal(await evalPage(`${field}.value`), 'typing')
    await evalPage(`${field}.select()`)
    await send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Backspace', code: 'Backspace', windowsVirtualKeyCode: 8 })
    await send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Backspace', code: 'Backspace', windowsVirtualKeyCode: 8 })
    await wait(`${field}.value === ''`)
    await send('Emulation.clearDeviceMetricsOverride')
  })

  await check('desktop sidebar stays put on window restore', async () => {
    const resize = (width, height) => send('Emulation.setDeviceMetricsOverride', {
      width, height, deviceScaleFactor: 1, mobile: false,
    })
    const sidebar = "document.querySelector('.sidebar')"
    try {
      await resize(1280, 800)
      await navigate('/', '#new')
      await wait(workspace)
      for (const { width, height, open } of [
        { width: 1280, height: 800, open: true },
        { width: 1024, height: 640, open: false },
      ]) {
        await resize(width, height)
        if (!open) {
          await evalPage(`document.querySelector('.tb-toggle[title^="Collapse sidebar"]').click()`)
          await wait(`getComputedStyle(${sidebar}).visibility === 'hidden'`)
        }
        const left = await evalPage(`${sidebar}.getBoundingClientRect().left`)
        // Model the transient viewport reported by a minimized webview.
        await resize(1, 1)
        await wait('innerWidth === 1 && innerHeight === 1')
        await sleep(400)
        assert.equal(await evalPage(`getComputedStyle(${sidebar}).position`), 'relative',
          'the docked rail must not become a compact overlay while minimized')
        await resize(width, height)
        await wait(`innerWidth === ${width} && innerHeight === ${height}`)
        const restored = await evalPage(`(async () => {
          const el = ${sidebar}
          const frames = []
          for (let i = 0; i < 4; i++) {
            await new Promise(requestAnimationFrame)
            frames.push({ left: el.getBoundingClientRect().left, collapsed: el.classList.contains('collapsed'), motion: el.getAnimations().length })
          }
          return frames
        })()`)
        assert.deepEqual(restored, Array.from({ length: 4 }, () => ({ left, collapsed: !open, motion: 0 })),
          `restoring a ${open ? 'docked' : 'collapsed'} sidebar at ${width}px must preserve its position and state`)
      }
    } finally {
      await send('Emulation.clearDeviceMetricsOverride')
    }
  })

  await check('the slow-start words stand clear of everything the startup screen draws', async () => {
    try {
      await send('Network.enable')
      await send('Network.setBlockedURLs', { urls: ['*/src/main.jsx*', '*/src/web-main.jsx*'] })
      await navigate('/', '#new')
      await evalPage(`localStorage.setItem('openremote-bot-names', JSON.stringify({ local: { bots: { a: {}, b: {}, c: {}, d: {}, e: {}, scout: {} } } }))`)
      for (const [width, height] of [[1520, 949], [1024, 768], [1024, 640], [760, 900], [1280, 320], [390, 844], [390, 320]]) {
        await send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false })
        for (const path of ['/', '/web.html']) for (const hash of ['#new', '#design-review', '#board', '#bots', '#bots/scout']) {
          await navigate(path, hash)
          await wait(visible('.startup-notice'))
          const hits = await evalPage(`(() => {
            // The longest words and both buttons, as a slow start ends up with.
            document.querySelector('[data-startup-status]').innerHTML = '<p class="startup-note">Waiting for the background service of RMA</p><div class="startup-native-actions" data-visible><button>Reload RMA</button><button>Connect by address instead</button></div>'
            for (const animation of document.getAnimations()) if (animation.effect.getComputedTiming().endTime !== Infinity) animation.finish()
            const seen = (el) => {
              if (!el.getClientRects().length) return false
              for (let at = el; at; at = at.parentElement) if (getComputedStyle(at).visibility === 'hidden' || getComputedStyle(at).opacity === '0') return false
              return true
            }
            const list = document.querySelector('.startup-bots').getBoundingClientRect()
            const drawn = [...document.querySelectorAll('.startup-bar, .startup-context, .startup-composer, .startup-chat-head, .startup-bot-head, .startup-bots-head, .startup-bots-find, .startup-bot-row')].filter(seen)
            return [...document.querySelectorAll('.startup-notice .startup-note, .startup-notice button')].flatMap((el) => {
              const word = el.getBoundingClientRect()
              const out = word.left < 0 || word.right > innerWidth || word.top < 0 || word.bottom > innerHeight
              return [...(out ? ['the edge'] : []), ...drawn.filter((other) => {
                const box = other.getBoundingClientRect()
                const bottom = other.matches('.startup-bot-row') ? Math.min(box.bottom, list.bottom) : box.bottom
                return word.left < box.right && word.right > box.left && word.top < bottom - .5 && word.bottom > box.top + .5
              }).map((other) => other.className)]
            })
          })()`)
          assert.deepEqual(hits, [], `${path}${hash} at ${width}x${height}`)
        }
      }
    } finally {
      await send('Network.setBlockedURLs', { urls: [] })
      await evalPage(`localStorage.removeItem('openremote-bot-names')`)
      await send('Emulation.clearDeviceMetricsOverride')
    }
  })

  await check('narrow sidebar travels both ways unless motion is reduced', async () => {
    try {
      await send('Emulation.setDeviceMetricsOverride', { width: 390, height: 730, deviceScaleFactor: 1, mobile: false })
      await navigate('/', '#new')
      await wait("Boolean(document.querySelector('.is-narrow .sidebar.collapsed'))")
      const slide = () => evalPage(`(async () => {
        const rail = document.querySelector('.sidebar')
        const start = rail.getBoundingClientRect().left
        document.querySelector('.tb-toggle[title*="sidebar"]').click()
        await new Promise(requestAnimationFrame)
        const moves = rail.getAnimations()
        const slide = moves.find(a => a.transitionProperty === 'transform')
        if (slide) slide.currentTime = slide.effect.getTiming().duration / 2
        const mid = rail.getBoundingClientRect().left
        for (const move of moves) move.finish()
        return { start, mid, end: rail.getBoundingClientRect().left }
      })()`)
      const opened = await slide()
      const closed = await slide()
      await send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'reduce' }] })
      const reduced = await slide()
      assert.ok(opened.start < opened.mid && opened.mid < opened.end, JSON.stringify(opened))
      assert.ok(closed.start > closed.mid && closed.mid > closed.end, JSON.stringify(closed))
      assert.equal(reduced.mid, reduced.end, 'the drawer should open immediately with reduced motion')
    } finally {
      await send('Emulation.setEmulatedMedia', { features: [] })
      await send('Emulation.clearDeviceMetricsOverride')
    }
  })
  await check('Settings and Mobile hold their place from the first frame when opened from the sidebar', async () => {
    try {
      await send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 760, deviceScaleFactor: 1, mobile: false })
      await navigate('/', '#new')
      for (const label of ['Settings', 'Mobile']) {
        const trigger = `.sb-foot [aria-label="${label}"]`
        await wait(visible(trigger))
        const { x, y } = await evalPage(`(() => {
          const b = document.querySelector('${trigger}').getBoundingClientRect()
          return { x: b.left + b.width / 2, y: b.top + b.height / 2 }
        })()`)
        for (const type of ['mousePressed', 'mouseReleased']) {
          await send('Input.dispatchMouseEvent', { type, x, y, button: 'left', clickCount: 1 })
        }
        await wait(visible('.vp-window'))
        const centers = await evalPage(`(() => {
          const panel = document.querySelector('.vp-window')
          const effects = panel.getAnimations()
          return [0, 0.25, 0.5, 1].map(fraction => {
            for (const a of effects) {
              a.pause()
              a.currentTime = fraction * a.effect.getTiming().duration
            }
            const box = panel.getBoundingClientRect()
            return [box.left + box.width / 2, box.top + box.height / 2]
          })
        })()`)
        // Settings fills the app under the title bar; Mobile floats over the whole window.
        const full = await evalPage("Boolean(document.querySelector('.vp-backdrop--full'))")
        assert.equal(full, label === 'Settings', `${label} opens ${full ? 'full screen' : 'as a window'}`)
        const middle = full
          ? await evalPage("(document.querySelector('.titlebar').getBoundingClientRect().bottom + innerHeight) / 2")
          : 380
        for (const [cx, cy] of centers) {
          assert.ok(Math.abs(cx - 640) < 1 && Math.abs(cy - middle) < 1, `${label}: ${JSON.stringify(centers)}`)
        }
        await evalPage("document.querySelector('.vp-window .stg-close, .vp-window .vp-close').click()")
        await wait("!document.querySelector('.vp-window')")
      }
    } finally {
      await send('Emulation.clearDeviceMetricsOverride')
    }
  })
  await check('navigation icons stay legible and the phone composer has one options control', async () => {
    const resize = (width, height) => send('Emulation.setDeviceMetricsOverride', {
      width, height, deviceScaleFactor: 1, mobile: false,
    })
    try {
      await resize(1280, 800)
      await navigate('/', '#new')
      try {
        await wait(visible('.sb-tool-tile'), 'Desktop toolbar did not render')
      } catch (error) {
        const detail = await evalPage(`({
          screen: document.body.innerText.trim().slice(0, 500),
          overlay: document.querySelector('vite-error-overlay')?.shadowRoot?.textContent?.slice(-1000),
        })`)
        throw new Error(`${error.message}: ${JSON.stringify(detail)}`)
      }
      for (const [selector, size] of [['.sb-tool-tile', 18], ['.sb-foot-tools .sb-foot-icon', 20]]) {
        const widths = await evalPage(`[...document.querySelectorAll('${selector}')].map(button => {
          const icon = button.querySelector(':scope > svg')
          return icon ? parseFloat(getComputedStyle(icon).width) : null
        })`)
        assert.ok(widths.length > 0, `Expected sidebar controls matching ${selector}`)
        for (const width of widths) assert.equal(width, size, `${selector} icon width`)
      }

      const model = "document.querySelector('.nc-foot [data-picker=model]')"
      const toolbarPositions = `[...document.querySelectorAll('.nc-foot :is(.ca-attach, [data-picker], .nc-send)')]
        .map(el => { const r = el.getBoundingClientRect(); return [r.x, r.y, r.width, r.height].map(Math.round) })`
      for (const height of [620, 490]) {
        await resize(390, height)
        await navigate('/', '#new')
        // The App, the model and the permission are in the box, not behind a button.
        for (const control of ['harness', 'model', 'permission']) await wait(visible(`.nc-foot [data-picker=${control}]`))
        assert.equal(await evalPage(`${model}.offsetHeight`), 44)
        await evalPage('Promise.all(document.querySelector(".newchat").getAnimations({ subtree: true }).map(a => a.finished.catch(() => {}))).then(() => true)')
        const toolbar = await evalPage(toolbarPositions)
        await evalPage(`${model}.click()`)
        await wait(visible('.nc-menu.is-phone'))
        assert.equal(await evalPage(`${model}.getAttribute('aria-expanded')`), 'true')
        assert.deepEqual(await evalPage(toolbarPositions), toolbar, 'Opening the model menu must not move the toolbar')
        await send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 })
        await send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 })
        await wait("!document.querySelector('.nc-menu')")
        assert.deepEqual(await evalPage(toolbarPositions), toolbar, 'Closing the model menu must not move the toolbar')
      }
    } finally {
      await send('Emulation.clearDeviceMetricsOverride')
    }
  })

  for (const path of ['/', '/web.html']) {
    await check(`${path}: missing entry bundle leaves a working reload link`, async () => {
      bundleUnavailable = true
      try {
        await navigate(path)
        await wait(visible('#ui-recovery .startup-workspace'), 'the startup workspace shows without the entry bundle')
        await wait(recovery, 'the startup workspace offers reload when the entry bundle is missing')
      } finally {
        bundleUnavailable = false
      }
      await evalPage(`void document.querySelector(${JSON.stringify(recoveryLink)}).click()`)
      await wait("document.getElementById('root')?.childElementCount > 0")
      assert.equal(await evalPage(recovery), false)
    })
  }
  for (const path of ['/', '/web.html']) {
    await check(`${path}: an uncaught shell render error leaves a visible reload link`, async () => {
      await navigate(path, '#fixture-crash')
      await wait("window.fixtureCrashed && document.getElementById('root')?.childElementCount === 0")
      await wait(recovery, 'the startup workspace offers reload after a shell render error')
    })
  }
  await check('a pane failure on the narrow web layout leaves the titlebar and drawer working', async () => {
    await send('Emulation.setDeviceMetricsOverride', {
      width: 390, height: 844, deviceScaleFactor: 1, mobile: true,
    })
    try {
      await navigate('/web.html', '#fixture-pane-crash')
      await wait(`${visible('.ph')} && ${visible('main .vb')}`)
      assert.equal(await evalPage("document.querySelector('main .vb-detail-msg')?.textContent"), 'Error: Fixture pane render failed')
      assert.equal(await evalPage(recovery), false)
      await evalPage('void document.querySelector(\'[aria-label="Open the sidebar"]\').click()')
      await wait(visible('.sidebar'))
    } finally {
      await send('Emulation.clearDeviceMetricsOverride')
    }
  })
  const resetPreview = (scenario) => fetch(`${origin}/__fixture/__preview/reset`, {
    method: 'POST', body: JSON.stringify({ scenario }),
  })
  await check('sidebar reveals project actions and remembers the Chats fold', async () => {
    const resize = (width, height) => send('Emulation.setDeviceMetricsOverride', {
      width, height, deviceScaleFactor: 1, mobile: false,
    })
    const moveMouse = (x, y) => send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y })
    const activate = async (key, code, windowsVirtualKeyCode) => {
      for (const type of ['keyDown', 'keyUp']) {
        await send('Input.dispatchKeyEvent', { key, code, windowsVirtualKeyCode, type })
      }
    }
    const query = (selector) => `document.querySelector(${JSON.stringify(selector)})`
    const header = query('.sb-projects-head')
    const organize = query('.sb-project-organize')
    const add = query('.sb-projects-head .sb-section-add')
    const rowAction = query('.project .sb-project-new')
    const toggle = query('.sb-chats-toggle')
    const chats = `document.getElementById(${toggle}.getAttribute('aria-controls'))`
    const opacity = (node, value) => `getComputedStyle(${node}).opacity === '${value}'`
    const anchor = `JSON.stringify(${header}.getBoundingClientRect())`
    await resize(1100, 800)
    await navigate('/', '#new')
    const prefs = await evalPage("localStorage.getItem('openremote-prefs')")
    try {
      await resetPreview('default')
      const created = await fetch(`${origin}/__fixture/sessions`, {
        method: 'POST', body: JSON.stringify({ harness: 'codex', workspace: '/preview/unfiled' }),
      })
      assert.ok(created.ok, 'create a fixture chat outside projects')
      const { id } = await created.json()
      const renamed = await fetch(`${origin}/__fixture/sessions/${id}/title`, {
        method: 'POST', body: JSON.stringify({ title: 'Unfiled smoke chat' }),
      })
      assert.ok(renamed.ok, 'name the fixture chat for search')
      const flatRow = query(`[data-chat-row="${id}"]`)

      // Switch through the actual menu. The reload below must keep Projects.
      await navigate('/', '#new')
      await wait("document.querySelector('.sb-projects-head')?.textContent.includes('Recent')", 'Activity is the default')
      await evalPage("document.querySelector('.sb-project-organize').click()")
      const projectsChoice = "[...document.querySelectorAll('[role=menuitemradio]')].find(b => b.textContent.trim() === 'Projects')"
      await wait("Boolean(" + projectsChoice + ")")
      assert.deepEqual(await evalPage("[...document.querySelectorAll('[role=menuitemradio]')].map(b => b.textContent.trim())"),
        ['Activity', 'Projects', 'Apps'], 'the sliders button offers every style directly')
      await evalPage("(" + projectsChoice + ").click()")
      await wait("localStorage.getItem('openremote-sidebar-style') === 'project'")
      await evalPage(`localStorage.setItem('openremote-prefs', JSON.stringify({
        ...JSON.parse(localStorage.getItem('openremote-prefs') || '{}'), sidebar_search: 'inline',
      }))`)
      await navigate('/', '#new')
      await wait(`${flatRow} && ${toggle}.getAttribute('aria-expanded') === 'true'`, 'Chats initially shows the unfiled fixture')
      assert.ok(await evalPage("matchMedia('(any-hover: hover)').matches"), 'the browser emulates a mouse')

      for (const [width, height] of [[1100, 800], [800, 365]]) {
        await resize(width, height)
        await evalPage(`document.documentElement.dataset.density = '${height < 400 ? 'compact' : 'comfortable'}'`)
        await moveMouse(width - 10, 100)
        // The first project under it too: on a short screen the list has to scroll to both.
        await evalPage(`${query('.project-head')}.scrollIntoView({ block: 'nearest' })`)
        await wait(`${opacity(organize, 1)} && ${opacity(add, 1)} && ${opacity(rowAction, 0)}`,
          'the section keeps its buttons with the pointer away, and a project shows none')
        const before = await evalPage(anchor)
        const { x, y, height: barHeight } = JSON.parse(before)
        await moveMouse(x + 10, y + barHeight / 2)
        assert.equal(await evalPage(anchor), before, 'header stays anchored as hover begins')
        await wait(`${opacity(organize, 1)} && ${opacity(add, 1)}`)
        assert.equal(await evalPage(anchor), before, 'header stays anchored under the pointer')
        assert.equal(await evalPage(opacity(rowAction, 0)), true, 'hovering the section does not reveal other rows')
        const row = await evalPage(`${query('.project-head')}.getBoundingClientRect().toJSON()`)
        await moveMouse(row.x + 10, row.y + row.height / 2)
        await wait(`${opacity(rowAction, 1)} && ${opacity(organize, 1)}`)
      }

      await moveMouse(790, 100)
      await activate('Tab', 'Tab', 9)
      await evalPage(`${organize}.focus()`)
      await wait(opacity(organize, 1))
      await evalPage(`${organize}.click()`)
      await wait(`${organize}.getAttribute('aria-expanded') === 'true' && ${opacity(organize, 1)}`)
      await activate('Escape', 'Escape', 27)

      await evalPage(`${toggle}.focus()`)
      await activate(' ', 'Space', 32)
      await wait(`${toggle}.getAttribute('aria-expanded') === 'false' && ${chats}.hidden && !${flatRow}`, 'Space folds Chats')
      assert.equal(await evalPage(`document.activeElement === ${toggle}`), true)
      assert.equal(await evalPage(visible('.project-head')), true, 'projects are not part of the fold')

      await navigate('/', '#new')
      await wait(`${toggle}?.getAttribute('aria-expanded') === 'false'`)
      const search = query('.side-tile.search input')
      await evalPage(`${search}.focus()`)
      await send('Input.insertText', { text: 'Unfiled smoke chat' })
      await wait(`${flatRow} && ${toggle}.getAttribute('aria-expanded') === 'true'`, 'Search finds the chat while Chats is folded')
      await evalPage(`document.querySelector('[aria-label="Clear search"]').click()`)
      await wait(`!${flatRow} && ${toggle}.getAttribute('aria-expanded') === 'false'`)
      await evalPage(`${toggle}.focus()`)
      await activate(' ', 'Space', 32)
      await wait(`${flatRow} && ${toggle}.getAttribute('aria-expanded') === 'true'`, 'Space unfolds Chats')

      await send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'reduce' }] })
      assert.equal(await evalPage(`getComputedStyle(${organize}).transitionDuration`), '0s')
      assert.equal(await evalPage(`getComputedStyle(${toggle}.firstElementChild).transitionDuration`), '0s')

      await send('Emulation.setTouchEmulationEnabled', { enabled: true })
      await moveMouse(790, 100)
      await wait(`matchMedia('(any-hover: none)').matches && ${opacity(organize, 1)} && ${opacity(add, 1)} && ${opacity(rowAction, 1)}`)
    } finally {
      await evalPage(`localStorage.removeItem('openremote-collapsed-chats')
        localStorage.removeItem('openremote-sidebar-style')
        if (${JSON.stringify(prefs)} === null) localStorage.removeItem('openremote-prefs')
        else localStorage.setItem('openremote-prefs', ${JSON.stringify(prefs)})`)
      await send('Emulation.setTouchEmulationEnabled', { enabled: false })
      await send('Emulation.setEmulatedMedia', { features: [] })
      await send('Emulation.clearDeviceMetricsOverride')
      await resetPreview('default')
    }
  })
  await check('sidebar opens app-wide search by default and remembers the inline opt-out', async () => {
    await send('Emulation.setDeviceMetricsOverride', { width: 1100, height: 850, deviceScaleFactor: 1, mobile: false })
    const shot = async (name) => {
      const dir = process.env.OPENREMOTE_SEARCH_SCREENSHOTS
      if (!dir) return
      const { data } = await send('Page.captureScreenshot', { format: 'png' })
      await writeFile(join(dir, `openremote-search-${name}.png`), Buffer.from(data, 'base64'))
    }
    const key = async (key, code, windowsVirtualKeyCode, modifiers = 0) => {
      const params = { key, code, windowsVirtualKeyCode, modifiers }
      await send('Input.dispatchKeyEvent', { ...params, type: 'keyDown' })
      await send('Input.dispatchKeyEvent', { ...params, type: 'keyUp' })
    }
    const openSearch = async () => {
      await evalPage("document.querySelector('.sb-search-launch').focus(); document.querySelector('.sb-search-launch').click()")
      await wait("document.activeElement.matches('.kb-palette input')")
    }
    await navigate('/', '#new')
    await wait(`${visible('.sb-search-launch')} && Boolean(document.querySelector('[data-chat-row="navigation"]'))`)
    assert.equal(await evalPage("document.querySelector('.sb-search-launch').title"), 'Search everything (Ctrl+K)')
    assert.equal(await evalPage(`(() => {
      const [start, search] = ['.sb-start .side-tile', '.sb-search-launch'].map(s => document.querySelector(s).getBoundingClientRect())
      return start.top === search.top && start.right < search.left
    })()`), true, 'Search shares the row of New chat')
    assert.equal(await evalPage(`(() => {
      const [start, bots, next] = ['.sb-start', '.sb-actions .sb-tool-tile', '.sb-list .sb-tool-tile'].map(s => document.querySelector(s).getBoundingClientRect().top)
      return bots - start === 31 && next - bots === 31
    })()`), true, 'Bots stays with New chat, and the tools that scroll follow at the same step')
    await openSearch()
    await shot('desktop')
    await key('Escape', 'Escape', 27)
    await wait("!document.querySelector('.kb-palette') && document.activeElement.matches('.sb-search-launch')")

    await openSearch()
    await send('Input.insertText', { text: 'Simplify navigation' })
    await wait("document.querySelector('.kb-item.cursor .kb-name')?.textContent === 'Simplify navigation'")
    await key('Enter', 'Enter', 13)
    await wait("location.hash === '#navigation' && !document.querySelector('.kb-palette')")

    await wait("document.querySelector('.cv-thread')?.textContent.includes('sample conversation data')")
    await key('k', 'KeyK', 75, 2)
    await wait("document.activeElement.matches('.kb-palette input')")
    await evalPage("document.querySelectorAll('.kb-scope')[1].click()")
    await send('Input.insertText', { text: 'sample conversation data' })
    await wait("document.querySelector('.kb-item.cursor .kb-excerpt')?.textContent.includes('sample conversation data')")
    await key('Enter', 'Enter', 13)
    await wait("document.activeElement.matches('[data-search-message]')")

    await evalPage(`localStorage.setItem('openremote-task-board', JSON.stringify({
      backlog: [{ id: 'fixture-board-card', title: 'Prepare the release notes', prompt: 'Draft the changelog' }]
    }))`)
    await key('k', 'KeyK', 75, 2)
    await wait("document.activeElement.matches('.kb-palette input')")
    await send('Input.insertText', { text: 'Prepare the release notes' })
    await wait("document.querySelector('.kb-item.cursor .kb-name')?.textContent === 'Prepare the release notes'")
    await shot('result')
    await key('Enter', 'Enter', 13)
    await wait("location.hash === '#board' && document.activeElement.matches('.bd-card-main[aria-expanded=true]')")

    await key('k', 'KeyK', 75, 2)
    await wait("document.activeElement.matches('.kb-palette input')")
    await send('Input.insertText', { text: 'inline sidebar search' })
    await wait("document.querySelector('.kb-item.cursor .kb-name')?.textContent === 'Use inline sidebar search'")
    await key('Enter', 'Enter', 13)
    await wait(visible('[aria-label="Use inline sidebar search"]'))
    await evalPage(`document.querySelector('[aria-label="Use inline sidebar search"]').click()`)
    await wait("Boolean(document.querySelector('.side-tile.search input'))")
    await key('Escape', 'Escape', 27)
    await wait("!document.querySelector('.kb-palette') && !document.querySelector('[aria-modal=true]')")

    await navigate('/', '#new')
    await wait(visible('.side-tile.search input'))
    await evalPage("document.querySelector('.side-tile.search input').focus()")
    await send('Input.insertText', { text: 'Simplify navigation' })
    await wait("Boolean(document.querySelector('[data-chat-row=navigation]')) && !document.querySelector('[data-chat-row=landing-page]')")
    await key('Escape', 'Escape', 27)
    await wait("Boolean(document.querySelector('[data-chat-row=landing-page]'))")
    await key('k', 'KeyK', 75, 2)
    await wait(visible('.kb-palette'))
    await send('Input.insertText', { text: 'inline sidebar search' })
    await wait("document.querySelector('.kb-item.cursor .kb-name')?.textContent === 'Use inline sidebar search'")
    await key('Enter', 'Enter', 13)
    await wait(visible('[aria-label="Use inline sidebar search"]'))
    await evalPage(`document.querySelector('[aria-label="Use inline sidebar search"]').click()`)
    await wait("Boolean(document.querySelector('.sb-search-launch'))")
    await key('Escape', 'Escape', 27)
    // A layer still closing at phone width steps back in history, and would take the next check's page with it.
    await wait("!document.querySelector('.kb-palette') && !document.querySelector('[aria-modal=true]')")
    await evalPage("localStorage.removeItem('openremote-prefs'); localStorage.removeItem('openremote-task-board')")
    await send('Emulation.clearDeviceMetricsOverride')
  })
  await check('web drawer opens search over the page, with a reachable close control', async () => {
    await send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true })
    try {
      await navigate('/web.html', '#fixture-pane-crash')
      await wait(visible('.ph-menu'))
      await evalPage("document.querySelector('.ph-menu').click()")
      await wait(visible('.sb-search-launch'))
      await evalPage("document.querySelector('.sb-search-launch').click()")
      try {
        await wait("document.activeElement.matches('.kb-palette input')")
      } catch (error) {
        const state = await evalPage(`({
          dialog: !!document.querySelector('.kb-palette'),
          focus: document.activeElement?.outerHTML.slice(0, 150),
          recovery: document.querySelector('#root')?.textContent.slice(0, 180),
        })`)
        throw new Error(`${error.message} (${JSON.stringify(state)})`)
      }
      await settled('.kb-palette')
      assert.equal(await evalPage(`(() => {
        const rect = document.querySelector('.kb-palette').getBoundingClientRect()
        return rect.left >= 0 && rect.right <= innerWidth && rect.top >= 0
      })()`), true)
      if (process.env.OPENREMOTE_SEARCH_SCREENSHOTS) {
        const { data } = await send('Page.captureScreenshot', { format: 'png' })
        await writeFile(join(process.env.OPENREMOTE_SEARCH_SCREENSHOTS, 'openremote-search-narrow.png'), Buffer.from(data, 'base64'))
      }
      await send('Input.insertText', { text: 'Privacy mode' })
      await wait("document.querySelector('.kb-item.cursor .kb-name')?.textContent === 'Privacy mode'")
      await evalPage("document.querySelector('.kb-item.cursor').click()")
      try {
        await wait(`document.activeElement.matches('[aria-label="Privacy mode"]')`)
      } catch (error) {
        const state = await evalPage(`({
          focus: document.activeElement?.outerHTML.slice(0, 150),
          shown: Boolean(document.querySelector('[data-stg=appearance-privacy]')?.getClientRects().length),
          hidden: document.querySelector('[data-stg=appearance-privacy]')?.closest('[hidden]')?.className,
          landed: document.querySelector('.stg-found')?.dataset.stg,
          title: document.querySelector('.wst-frame-head h1')?.textContent,
        })`)
        throw new Error(`${error.message} (${JSON.stringify(state)})`)
      }
      await wait("!document.querySelector('.app-frame[data-drawer], .kb-palette')", 'search and the drawer closed')
    } finally {
      await send('Emulation.clearDeviceMetricsOverride')
    }
  })
  await check('web drawer switch opens Teams and Cloud leaves it, with nothing below it moving', async () => {
    await send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true })
    const segment = (label) => `[...document.querySelectorAll('.mode-switch button')].find(b => b.textContent.trim() === '${label}')`
    const toolsTop = "document.querySelector('.sidebar .sb-tool-tile').getBoundingClientRect().top"
    try {
      await navigate('/web.html', '#fixture-pane-crash')
      await wait(visible('.ph-menu'))
      await evalPage("document.querySelector('.ph-menu').click()")
      await wait(visible('.mode-switch'))
      assert.deepEqual(await evalPage("[...document.querySelectorAll('.mode-switch button')].map(b => b.textContent.trim())"), ['Cloud', 'Teams'])
      assert.equal(await evalPage("Boolean(document.querySelector('.sb-foot [aria-label=\"Teams\"]'))"), false)
      const before = await evalPage(toolsTop)
      await evalPage(`${segment('Teams')}.click()`)
      await wait(visible('.teams-panel'), 'the Teams page')
      await evalPage("document.querySelector('.ph-menu').click()")
      await wait(`${segment('Teams')}?.getAttribute('aria-pressed') === 'true'`, 'Teams chosen in the switch')
      assert.equal(await evalPage(toolsTop), before)
      await evalPage(`${segment('Cloud')}.click()`)
      await wait("!document.querySelector('.teams-panel')", 'the Teams page closed')
    } finally {
      await send('Emulation.clearDeviceMetricsOverride')
    }
  })
  await check('web settings use one phone directory, keep browsers collapsed, and open the searched preference', async () => {
    await send('Emulation.setDeviceMetricsOverride', { width: 390, height: 670, deviceScaleFactor: 1, mobile: true })
    const nav = 'document.querySelector(".wst nav")'
    const setting = label => `[...${nav}.querySelectorAll('button')].find(button => button.querySelector('strong')?.textContent === '${label}')`
    try {
      await navigate('/web.html', '#fixture-settings')
      await wait(visible('.ph-menu'))
      await evalPage("document.querySelector('.ph-menu').click()")
      await wait(visible('.sb-foot [aria-label="Settings"]'))
      await evalPage(`document.querySelector('.sb-foot [aria-label="Settings"]').click()`)
      await wait(visible('.wst nav'))
      assert.equal(await evalPage(visible('.wst-content')), false)
      await evalPage(`${setting('Devices')}.click()`)
      await wait(visible('.machines-row'))
      assert.equal(await evalPage(visible('.wst nav')), false)
      assert.equal(await evalPage("document.querySelector('.machines-directory .machines-name').textContent"), 'Fixture computer')
      const older = "[...document.querySelectorAll('.machines-others button')].find(button => button.textContent === 'Show 3 older browsers')"
      const browsers = "document.querySelectorAll('.machines-others .machines-row').length"
      await wait(`Boolean(${older})`)
      assert.equal(await evalPage(browsers), 1)
      await evalPage(`${older}.click()`)
      await wait(`${browsers} === 4`)
      await evalPage(`document.querySelector('[aria-label="Back to settings"]').click()`)
      await wait(visible('.wst nav'))
      await evalPage(`(() => {
        const search = document.querySelector('.wst-search input')
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(search, 'reduce motion')
        search.dispatchEvent(new Event('input', { bubbles: true }))
      })()`)
      await wait(visible('.wst-result'))
      await evalPage("document.querySelector('.wst-result').click()")
      await wait(visible('.wst [role="switch"][aria-label="Reduce motion"]'))
      assert.equal(await evalPage("document.activeElement.getAttribute('aria-label')"), 'Reduce motion')
      assert.equal(await evalPage("Boolean(document.querySelector('.wst .stg-side'))"), false)
      await wait('history.state?.backDepth === 2')
      await evalPage('history.back()')
      await wait(visible('.wst nav'))
      await evalPage(`document.querySelector('[aria-label="Close settings"]').click()`)
      await wait("!document.querySelector('.wst') && !history.state?.backDepth")
    } finally {
      await send('Emulation.clearDeviceMetricsOverride')
    }
  })
  await check('Apps window stays anchored across app changes, delayed usage and update failures', async () => {
    appsFixture = true
    delayedAppUsage = true
    const resize = (width, height) => send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false })
    const press = (selector) => evalPage(
      `void document.querySelector(${JSON.stringify(selector)}).click()`
    )
    const shot = async (name) => {
      const dir = process.env.OPENREMOTE_APPS_SCREENSHOTS
      if (!dir) return
      const { data } = await send('Page.captureScreenshot', { format: 'png' })
      await writeFile(join(dir, `rma-apps-${name}.png`), Buffer.from(data, 'base64'))
    }
    const bounds = (selector) => evalPage(`document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect().toJSON()`)
    const open = async ({ web = false } = {}) => {
      // New chat's App picker opens it.
      if (web) await navigate('/web.html', '#fixture-settings')
      else await navigate('/', '#new')
      const picker = '.newchat [data-picker=harness]'
      await wait(`${visible(picker)} && !document.querySelector(${JSON.stringify(picker)}).disabled`)
      await press(picker)
      const manageApps = "[...document.querySelectorAll('button')].find(button => button.textContent.trim() === 'Manage apps…')"
      await wait(`Boolean(${manageApps}?.getClientRects().length)`)
      await evalPage(`${manageApps}.click()`)
      await wait(visible('.dv-apps-app-head'))
    }
    const windowSelector = '.dv-apps--window'
    const heading = '.dv-apps-app-head'
    const disclosure = '.dv-install-more > summary'
    const choose = (app) => evalPage(`[...document.querySelectorAll('.dv-apps-nav-item')].find(el => el.textContent.startsWith(${JSON.stringify(app)})).click()`)
    try {
      for (const [width, height] of [[1280, 800], [816, 576], [760, 430]]) {
        await resize(width, height)
        await open()
        await wait("document.querySelector('.dv-apps-accounts .dv-apps-account-meta')?.textContent === 'Checking limits…'")
        // Let the opening transition finish before measuring the layout.
        await settled(windowSelector)
        const frame = await bounds(windowSelector)
        const appTitle = await bounds(heading)
        const detailsAnchor = await bounds(disclosure)
        assert.equal(frame.width, Math.min(1000, width - 48), 'the window uses the available width up to its desktop size')
        assert.ok(frame.x >= 0 && frame.y >= 0 && frame.right <= width && frame.bottom <= height)
        await wait("document.querySelector('.dv-apps-accounts .dv-apps-account-meta')?.textContent.includes('RMA will try again')")
        assert.deepEqual(await bounds(disclosure), detailsAnchor)
        assert.equal(await evalPage("document.querySelector('.dv-apps-status').childElementCount"), 0)
        if (width !== 760) await shot(width === 1280 ? 'desktop' : 'compact')
        await press('.dv-apps-check-btn')
        await wait(visible('.dv-apps-check-note'))
        assert.deepEqual(await bounds(windowSelector), frame)
        assert.deepEqual(await bounds(heading), appTitle)
        await press(disclosure)
        assert.equal(await evalPage("document.querySelector('.dv-install-more').open"), true)
        await choose('OpenCode')
        await wait("document.querySelector('.dv-apps-app-title h3').textContent === 'OpenCode'")
        assert.deepEqual(await bounds(windowSelector), frame, 'native settings do not resize or move the window')
        assert.deepEqual(await bounds(heading), appTitle)
        const nav = '.dv-apps-nav'
        if (width === 760) {
          assert.equal(await evalPage(`(() => { const el = document.querySelector(${JSON.stringify(nav)}); el.scrollTop = el.scrollHeight; return el.scrollTop > 0 })()`), true, 'the directory scrolls independently on a short screen')
        }
        if (width === 1280) {
          delayedAppUsage = false
          await choose('Codex')
          await wait("document.querySelector('.dv-apps-accounts')?.textContent.includes('Work')")
          await wait(visible('.dv-apps-accounts .usage-bar'))
          assert.deepEqual(await bounds(heading), appTitle)
          delayedAppUsage = true
        }
        await choose('Add another App')
        await wait("document.querySelector('.dv-apps-nav-item[aria-current]').textContent.includes('Add another App')")
        assert.deepEqual(await bounds(windowSelector), frame)
        await press('[aria-label="Close Apps"]')
        await wait("!document.querySelector('.dv-apps')")
      }

      delayedAppUsage = false
      await resize(390, 720)
      await open()
      await wait(visible('.dv-apps[data-phone-screen] .dv-apps-app-picker'))
      await wait(visible('.dv-apps-accounts .usage-bar'))
      assert.equal(await evalPage(visible('.dv-apps-nav')), false)
      await settled('.dv-apps')
      const phone = await bounds('.dv-apps')
      assert.equal(phone.width, 390)
      assert.equal(phone.height, 720)
      await shot('phone')
      await press('.dv-apps-app-picker')
      await wait(visible('[role="listbox"][aria-label="Choose app"]'))
      await evalPage("[...document.querySelectorAll('[role=option]')].find(option => option.textContent.includes('OpenCode')).click()")
      await wait("document.querySelector('.dv-apps-app-picker').textContent.includes('OpenCode')")
      await press('.dv-apps .screen-back')
      await wait("!document.querySelector('.dv-apps')")
      await resize(1280, 800)
      await wait('innerWidth === 1280 && !history.state?.backDepth', 'desktop history settled')
      await open({ web: true })
      await wait("document.querySelector('.dv-apps-target')?.textContent.includes('Fixture computer')")
      await choose('Codex')
      await wait(visible('.dv-apps-accounts .usage-bar'))
      await shot('accounts')
      await press('[aria-label="Close Apps"]')
      await wait("!document.querySelector('.dv-apps')")
    } finally {
      delayedAppUsage = false
      appsFixture = false
      await send('Emulation.clearDeviceMetricsOverride')
      await wait('!history.state?.backDepth', 'desktop history settled')
    }
  })
  await check('Stop reply ends the current turn in one click', async () => {
    try {
      for (const [width, height] of [[1200, 760], [390, 480]]) {
        await send('Emulation.setDeviceMetricsOverride', { width: 1200, height: 760, deviceScaleFactor: 1, mobile: false })
        // Leaving the phone layout can traverse its overlay history. Let that
        // finish so Chromium does not abort the upcoming fixture navigation.
        await wait('innerWidth === 1200 && !history.state?.backDepth', 'desktop history settled')
        assert.equal((await resetPreview('questions')).status, 200)
        await navigate('/')
        await until(() => evalPage(`document.querySelector('[data-chat-row="design-review"]') !== null`),
          'sample chat ready', 30000)
        await evalPage(`document.querySelector('[data-chat-row="design-review"]').click()`)
        const stop = `document.querySelector('.cv-stop-button')`
        await wait(visible('.cv-question-form'))
        await send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false })
        await wait(visible('.cv-stop-button'))
        turnStops = 0
        // The new width moves the button, and a click where it was misses it.
        const point = await until(() => evalPage(`(async () => {
          const at = () => { const { x, y, width, height } = ${stop}.getBoundingClientRect(); return { x: x + width / 2, y: y + height / 2 } }
          const before = at()
          await new Promise((done) => setTimeout(done, 100))
          const now = at()
          const there = ${stop}.contains(document.elementFromPoint(now.x, now.y))
          return there && now.x === before.x && now.y === before.y ? now : null
        })()`), 'Stop is at rest')
        for (const type of ['mousePressed', 'mouseReleased']) {
          await send('Input.dispatchMouseEvent', { type, ...point, button: 'left', clickCount: 1 })
        }
        await wait(`!${stop}`, 'turn stopped')
        assert.equal(turnStops, 1)
      }
    } finally {
      await resetPreview('default')
      await send('Emulation.clearDeviceMetricsOverride')
    }
  })
  await check('Needs you distinguishes questions and approvals without separate decision reads', async () => {
    assert.equal((await resetPreview('attention')).status, 200)
    const shot = async (name) => {
      const dir = process.env.OPENREMOTE_ATTENTION_SCREENSHOTS
      if (!dir) return
      const { data } = await send('Page.captureScreenshot', { format: 'png', captureBeyondViewport: false })
      await writeFile(join(dir, `openremote-attention-${name}.png`), Buffer.from(data, 'base64'))
    }
    try {
      await send('Emulation.setDeviceMetricsOverride', { width: 1100, height: 850, deviceScaleFactor: 1, mobile: false })
      await evalPage("localStorage.setItem('openremote-prefs', JSON.stringify({ sidebar_search: 'inline' }))")
      decisionReads = 0
      await navigate('/', '#new')
      await wait("document.querySelectorAll('.sb-requests [data-attention-row]').length === 2", 'both requests surface without expanding a dock')
      assert.deepEqual(await evalPage("[...document.querySelectorAll('.sb-requests [data-attention-row]')].map(el => el.dataset.attentionRow)"),
        ['design-review', 'navigation'])
      assert.deepEqual(await evalPage("[...document.querySelectorAll('.attention-prompt')].map(el => el.textContent)"),
        ['Which storage should the first version use?', 'Review action'])
      assert.equal(await evalPage("document.querySelector('.attention-more-count [aria-hidden]').textContent"), '+1')
      assert.equal(await evalPage("document.querySelectorAll('[data-chat-row=design-review]').length"), 1)
      assert.equal(await evalPage("document.querySelector('.sb-requests [data-chat-row=design-review] .sb-mark').dataset.mark"),
        'waiting', 'the one waiting row carries its amber mark')
      assert.equal(await evalPage(`[...document.querySelectorAll('.attention-prompt, .sb-requests .chat-title')].every(el =>
        el.scrollHeight <= el.clientHeight + 1)`), true, 'the question and title fit in the compact sidebar')
      assert.equal(decisionReads, 0, 'the sidebar needed only the sessions response')
      await shot('desktop')
      await evalPage("document.querySelector('[aria-label=\"Search projects and chats\"]').focus()")
      await send('Input.insertText', { text: 'an unrelated search' })
      await wait("document.querySelector('[aria-label=\"Search projects and chats\"]').value === 'an unrelated search'")
      assert.equal(await evalPage("document.querySelectorAll('.sb-requests [data-chat-row]').length"), 2)
      await evalPage("document.querySelector('.sidebar [aria-label=\"Clear search\"]').click()")
      await wait("document.activeElement.matches('[aria-label=\"Search projects and chats\"]') && document.activeElement.value === ''",
        'clearing sidebar search restores the empty field and its focus')
      await evalPage("document.querySelector('[data-attention-row]').focus()")
      const key = async (key, vk, text) => {
        const params = { key, code: key, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk }
        await send('Input.dispatchKeyEvent', { ...params, type: 'keyDown', text })
        await send('Input.dispatchKeyEvent', { ...params, type: 'keyUp' })
      }
      await key('ArrowDown', 40)
      assert.equal(await evalPage("document.activeElement.dataset.attentionRow"), 'navigation')
      await key('ArrowUp', 38)
      assert.equal(await evalPage("document.activeElement.dataset.attentionRow"), 'design-review')
      await key('Enter', 13, '\r')
      await wait("location.hash === '#design-review'", 'Enter opens the waiting chat')
      await wait(visible('.cv-question-form'), 'the full question is visible in the open chat')
      assert.equal(await evalPage("document.querySelector('[data-chat-row=design-review]').getAttribute('aria-current')"), 'page')
      await send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: false })
      await wait("innerWidth === 390 && document.querySelector('.sidebar')?.classList.contains('collapsed')")
      await evalPage("document.querySelector('.tb-toggle[title^=\"Expand sidebar\"]').click()")
      await wait("document.querySelector('.sidebar')?.getBoundingClientRect().left > -0.5",
        'the narrow sidebar finished sliding into place')
      assert.equal(await evalPage(`[...document.querySelectorAll('.attention-content')].every(el =>
        el.scrollWidth <= el.clientWidth)`), true, 'the narrow sidebar keeps the content inside the row')
      await shot('narrow')
    } finally {
      await evalPage("localStorage.removeItem('openremote-prefs')")
      await send('Emulation.clearDeviceMetricsOverride')
      // The narrow sidebar was open as an overlay with its own history entry.
      // Leaving the narrow layout traverses it back; let that finish so it
      // cannot abort the next check's fixture navigation.
      await wait('innerWidth > 390 && !history.state?.backDepth', 'desktop history settled')
      await resetPreview('default')
    }
  })
  await check('questions retry and reopen as history; Send dismisses them and sends now', async () => {
    const resetQuestions = resetPreview
    const shot = async (name) => {
      const dir = process.env.OPENREMOTE_QUESTION_SCREENSHOTS
      if (!dir) return
      const { data } = await send('Page.captureScreenshot', { format: 'png', captureBeyondViewport: false })
      await writeFile(join(dir, `openremote-question-${name}.png`), Buffer.from(data, 'base64'))
    }
    assert.equal((await resetQuestions('questions')).status, 200)
    const chatRow = "[...document.querySelectorAll('.chat-row')].find(el => el.textContent.includes('Polish the chat composer'))"
    const openQuestionChat = async () => {
      await navigate('/')
      await wait("Boolean(" + chatRow + ")")
      await evalPage("(" + chatRow + ").click()")
    }
    try {
      questionDraftPosts = 0
      questionAnswerPosts = 0
      await send('Emulation.setDeviceMetricsOverride', { width: 1100, height: 900, deviceScaleFactor: 1, mobile: false })
      await openQuestionChat()
      await wait(visible('.cv-question-form'))
      await wait(`(() => {
        const prompt = document.querySelector('.cv-question legend').getBoundingClientRect()
        const pane = document.querySelector('.cv-scroll').getBoundingClientRect()
        return prompt.top >= pane.top && prompt.bottom <= pane.bottom
      })()`, 'the first question is visible without scrolling back')
      assert.equal(await evalPage("document.querySelectorAll('.cv-question input[type=radio]').length"), 3)
      assert.equal(await evalPage("document.querySelector('.cv-question-submit').textContent"), 'Next')
      assert.equal(await evalPage("document.querySelector('.cv-question-progress').textContent"), 'Question 1 of 2')
      assert.equal(await evalPage("document.querySelectorAll('.cv-question input[type=checkbox]').length"), 0)
      assert.equal(await evalPage("document.querySelector('.cv-question-submit').disabled"), true)
      assert.equal(await evalPage("document.querySelector('.cv-queue-steer').disabled"), true)
      assert.equal(await evalPage("Array.from(document.querySelectorAll('button')).some(button => button.textContent.trim() === 'Go to question')"), false)
      const scrollToCard = () => evalPage("document.querySelector('.cv-question').scrollIntoView({ block: 'start' })")
      await scrollToCard()
      await shot('live')
      await send('Emulation.setDeviceMetricsOverride', { width: 375, height: 844, deviceScaleFactor: 1, mobile: false })
      await wait("innerWidth === 375")
      await scrollToCard()
      await wait("document.querySelector('.cv-question').scrollWidth <= document.querySelector('.cv-question').clientWidth", 'the question fits a phone width once the layout has settled')
      await wait(`document.querySelector('.cv-question-submit').getBoundingClientRect().bottom
        <= document.querySelector('.cv-scroll').getBoundingClientRect().bottom`, 'Next fits above the composer')
      await shot('narrow')
      await send('Emulation.setDeviceMetricsOverride', { width: 1100, height: 900, deviceScaleFactor: 1, mobile: false })
      await evalPage("document.querySelector('.cv-composer textarea').focus()")
      await send('Input.insertText', { text: 'This is a draft' })
      refuseQueueEditOnce = true
      await evalPage("document.querySelector('[aria-label=\"Edit queued message\"]').click()")
      await wait("document.querySelector('.cv-composer')?.textContent.includes('Fixture queued message was not removed')")
      assert.equal(await evalPage(visible('.cv-queue-row')), true)
      assert.equal(await evalPage("document.querySelector('.cv-composer textarea').value.trim()"), 'This is a draft')
      await evalPage("document.querySelectorAll('.cv-question input[type=radio]')[2].click()")
      await wait(visible('.cv-question-custom'))
      await wait("document.activeElement.matches('.cv-question-custom')")
      const enterAnswer = async (modifiers = 0) => {
        const key = { key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13, modifiers }
        await send('Input.dispatchKeyEvent', { ...key, type: 'keyDown', text: '\r' })
        await send('Input.dispatchKeyEvent', { ...key, type: 'keyUp' })
      }
      await send('Input.insertText', { text: 'A database, with replication' })
      await enterAnswer(8)
      assert.equal(await evalPage("document.querySelector('.cv-question-custom').value"), 'A database, with replication\n')
      await enterAnswer()
      await wait("document.querySelector('.cv-question-progress')?.textContent === 'Question 2 of 2'")
      assert.equal(questionAnswerPosts, 0, 'Next never sends a partial answer')
      assert.equal(await evalPage("document.activeElement.matches('.cv-question legend')"), true)
      assert.equal(await evalPage("document.querySelector('.cv-question-submit').textContent"), 'Send answers')
      assert.equal(await evalPage("document.querySelector('.cv-question-submit').disabled"), true)
      assert.equal(await evalPage("document.querySelectorAll('.cv-question input[type=checkbox]').length"), 3)
      await evalPage("document.querySelectorAll('.cv-question input[type=checkbox]')[0].click(); document.querySelectorAll('.cv-question input[type=checkbox]')[1].click()")
      await shot('final-step')
      await send('Emulation.setDeviceMetricsOverride', { width: 375, height: 844, deviceScaleFactor: 1, mobile: false })
      await wait("innerWidth === 375")
      await scrollToCard()
      await wait(`(() => {
        const card = document.querySelector('.cv-question')
        const back = card.querySelector('.cv-question-back').getBoundingClientRect()
        const send = card.querySelector('.cv-question-submit').getBoundingClientRect()
        return card.scrollWidth <= card.clientWidth && back.top === send.top
          && send.bottom <= document.querySelector('.cv-scroll').getBoundingClientRect().bottom
      })()`, 'the final actions fit side by side above the composer')
      await shot('narrow-final')
      await send('Emulation.setDeviceMetricsOverride', { width: 1100, height: 900, deviceScaleFactor: 1, mobile: false })
      await evalPage("document.querySelector('.cv-question-back').click()")
      await wait(visible('.cv-question-custom'))
      assert.equal(await evalPage("document.querySelector('.cv-question-custom').value"), 'A database, with replication\n')
      await evalPage("document.querySelector('.cv-question-submit').click()")
      await wait("document.querySelectorAll('.cv-question input[type=checkbox]:checked').length === 2")
      await evalPage("[...document.querySelectorAll('.chat-row')].find(el => el.textContent.includes('Simplify navigation')).click()")
      await wait("!document.querySelector('.cv-question-form')")
      await evalPage("(" + chatRow + ").click()")
      await wait("document.querySelector('.cv-question-progress')?.textContent === 'Question 2 of 2'")
      assert.equal(await evalPage("document.querySelectorAll('.cv-question input[type=checkbox]:checked').length"), 2)
      refuseAnswerOnce = true
      await evalPage("document.querySelector('.cv-question-submit').click()")
      await wait("document.querySelector('.cv-question-error')?.textContent.includes('Fixture answer')")
      assert.equal(await evalPage("document.querySelectorAll('.cv-question input[type=checkbox]:checked').length"), 2)
      await evalPage("document.querySelector('.cv-question-submit').focus()")
      await send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13, modifiers: 2 })
      await send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13, modifiers: 2 })
      await wait("document.querySelector('.cv-question-history summary')?.textContent.includes('Answered')")
      assert.equal(questionAnswerPosts, 2, 'one final request and one retry')
      await wait("!document.querySelector('.sb-requests') && document.querySelector('[data-chat-row=design-review]')?.querySelector('.sb-mark').dataset.mark !== 'waiting'")
      assert.equal(await evalPage("document.querySelector('.cv-composer textarea').value.trim()"), 'This is a draft')
      assert.equal(questionDraftPosts, 0)
      await openQuestionChat()
      await wait(visible('.cv-question-history summary'))
      assert.equal(await evalPage("document.querySelector('.cv-question-history').open"), false)
      await shot('history')
      await evalPage("document.querySelector('.cv-question-history summary').click()")
      await wait(visible('.cv-question-record'))
      assert.equal(await evalPage("[...document.querySelectorAll('.cv-question-answer')].map(el => el.textContent).join('|')"), 'A database, with replication|Daily backups, Export')
      await evalPage("document.querySelector('[aria-label=\"Edit queued message\"]').click()")
      await wait("!document.querySelector('.cv-queue-row') && document.querySelector('.cv-composer textarea').value.startsWith('Already queued before the question')")

      await resetQuestions('questions')
      await openQuestionChat()
      await wait(visible('.cv-question-form'))
      await evalPage(`(() => {
        const input = document.querySelector('.cv-composer textarea')
        input.focus()
        input.select()
      })()`)
      await send('Input.insertText', { text: 'Use the database already running on this machine.' })
      await wait("Boolean(document.querySelector('[aria-label=\"Send answer\"]:enabled'))")
      await send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13 })
      await send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13 })
      await wait("document.querySelector('.cv-question-history summary')?.textContent.includes('Replied')")
      await wait("document.querySelector('.cv-composer textarea').value === ''")
      assert.equal(questionDraftPosts, 0, 'a reply is not a prompt, a steer, or a queued message')

      // Closing the question instead is a choice of its own.
      await resetQuestions('questions')
      await openQuestionChat()
      await wait(visible('.cv-question-form'))
      const message = 'Send this while the App waits'
      const dismiss = "[...document.querySelectorAll('.cv-strip[data-kind=question] button')].find(el => el.textContent === 'Dismiss and send')"
      await evalPage("document.querySelector('.cv-composer textarea').focus()")
      await send('Input.insertText', { text: message })
      await wait(`Boolean((${dismiss}) && !(${dismiss}).disabled)`)
      refuseDismissOnce = true
      const field = "Math.round(document.querySelector('.cv-composer textarea').getBoundingClientRect().top)"
      const before = await evalPage(field)
      await evalPage(`(${dismiss}).click()`)
      const refused = "document.querySelector('.cv-strip[data-kind=problem]:has(.cv-held)')"
      await wait(`${refused}?.textContent.includes('Fixture could not dismiss the question')`)
      assert.equal(await evalPage(visible('.cv-question-form')), true)
      // The refused message is held over the box with its own words, and the
      // box is free for the next one.
      assert.equal(await evalPage(`${refused}.querySelector('.cv-held-words').textContent`), message)
      assert.equal(await evalPage("document.querySelector('.cv-composer textarea').value"), '')
      assert.equal(await evalPage(field), before, 'the field stays where it was')
      await evalPage(`[...${refused}.querySelectorAll('button')].find(el => el.textContent === 'Try again').click()`)
      await wait(`!document.querySelector('.cv-question-form') && document.querySelector('.cv-thread').textContent.includes(${JSON.stringify(message)})`)
      await wait("document.querySelector('.cv-question-history summary')?.textContent.includes('Dismissed by you')")
      await wait("document.querySelector('.cv-composer textarea').value === ''")
      assert.equal(await evalPage("document.querySelectorAll('.cv-queue-row').length"), 1, 'only the pre-existing message is queued')
      assert.equal(questionAnswerPosts, 3, 'only the earlier answer, its retry and the typed answer reach the question endpoint')
      assert.equal(questionDraftPosts, 2, 'the send and its deliberate retry reach the message endpoint once each')
    } finally {
      await send('Emulation.clearDeviceMetricsOverride')
      await resetQuestions('default')
      refuseAnswerOnce = false
      refuseDismissOnce = false
      refuseQueueEditOnce = false
    }
  })
  await check('new chat hands off the composer without scrolling the transcript, respecting both motion settings', async () => {
    try {
      for (const mode of ['full', 'system', 'app', 'phone']) {
        const phone = mode === 'phone'
        await send('Emulation.setDeviceMetricsOverride', {
          width: phone ? 390 : 1280, height: 800, deviceScaleFactor: 1, mobile: phone,
        })
        await send('Emulation.setEmulatedMedia', { features: [
          { name: 'prefers-reduced-motion', value: mode === 'system' ? 'reduce' : 'no-preference' },
        ] })
        await navigate('/', '#new')
        await wait(visible('.nc-box textarea'))
        await evalPage("document.querySelector('.nc-box textarea').focus()")
        // One line at either width: the box is as tall with it as without.
        await send('Input.insertText', { text: phone ? 'Review the build' : 'Review the build and check the navigation changes' })
        await wait(visible('.nc-box .nc-send:enabled'))
        const result = await evalPage(`(async () => {
          document.documentElement.toggleAttribute('data-reduce-motion', ${mode === 'app'})
          const source = document.querySelector('.nc-box').getBoundingClientRect()
          const first = new Promise(resolve => {
            const observer = new MutationObserver(() => {
              const box = document.querySelector('.chatview .cv-box')
              if (!box) return
              observer.disconnect()
              resolve(box.getBoundingClientRect())
            })
            observer.observe(document.querySelector('main'), { childList: true, subtree: true })
          })
          document.querySelector('.nc-box .nc-send').click()
          const start = await first
          const scroller = document.querySelector('.cv-scroll')
          const firstTop = scroller.getBoundingClientRect().top
          let drift = 0
          let maxScroll = 0
          const box = document.querySelector('.chatview .cv-box')
          do {
            await new Promise(requestAnimationFrame)
            maxScroll = Math.max(maxScroll, scroller.scrollTop)
            drift = Math.max(drift, Math.abs(scroller.getBoundingClientRect().top - firstTop))
          } while (box.getAnimations().length || scroller.getAnimations().length)
          return { origin: source.top, start: start.top, end: box.getBoundingClientRect().top, maxScroll, drift }
        })()`)
        await wait(visible('.cv-user'))
        assert.equal(result.maxScroll, 0, `${mode}: the first message must not create scroll overflow`)
        assert.ok(result.drift < 1, `${mode}: the transcript moved ${result.drift}px during the handoff`)
        assert.ok(Math.abs(result.start - result.origin) < 1, `${mode}: wrong first frame ${JSON.stringify(result)}`)
        assert.ok(Math.abs(result.end - result.origin) < 1, `${mode}: the message box moved ${JSON.stringify(result)}`)
      }
    } finally {
      await send('Emulation.setEmulatedMedia', { features: [] })
      await send('Emulation.clearDeviceMetricsOverride')
      await resetPreview('default')
    }
  })
  await check('a broken sidebar row leaves navigation and the other chats intact', async () => {
    await navigate('/', '', '&rowFault=1')
    await wait("document.querySelector('.sidebar')?.textContent.includes('Simplify navigation') && [...document.querySelectorAll('.chat-row')].some(el => el.textContent === 'Open chat')")
    assert.equal(await evalPage(workspace), true)
    assert.equal(await evalPage(recovery), false)
  })

  await check('a broken transcript item leaves its sibling messages and composer intact', async () => {
    await navigate('/', '', '&messageFault=1')
    const chatRow = "[...document.querySelectorAll('.chat-row')].find(el => el.textContent.includes('Polish the chat composer'))"
    await wait("Boolean(" + chatRow + ")")
    await evalPage("(" + chatRow + ").click()")
    await wait("document.querySelector('.cv-thread .vb-component')?.textContent.includes('Transcript item unavailable')")
    assert.equal(await evalPage("document.querySelector('.cv-thread').textContent.includes('sample conversation data')"), true)
    assert.equal(await evalPage(visible('.cv-composer textarea')), true)
    assert.equal(await evalPage(workspace), true)
  })

  await check('a broken composer widget leaves the composer, transcript and sidebar intact', async () => {
    await navigate('/', '', '&composerFault=1')
    const chatRow = "[...document.querySelectorAll('.chat-row')].find(el => el.textContent.includes('Polish the chat composer'))"
    await wait("Boolean(" + chatRow + ")")
    await evalPage("(" + chatRow + ").click()")
    await wait("Boolean(window.fixtureWidgetFailed && document.querySelector('.cv-composer textarea'))")
    assert.equal(await evalPage("document.querySelector('.cv-thread').textContent.includes('sample conversation data')"), true)
    assert.equal(await evalPage(workspace), true)
  })
  await check('a malformed session poll does not discard the working workspace or its last good list', async () => {
    await navigate('/')
    await wait(`${workspace} && document.body.innerText.includes('Polish the chat composer')`)
    assert.equal(await evalPage(recovery), false)
    daemonMode = 'malformed'
    await until(() => badReads > 0, 'No malformed session poll reached the UI')
    await sleep(300)
    assert.equal(await evalPage(workspace), true)
    assert.equal(await evalPage("document.body.innerText.includes('Polish the chat composer')"), true)
    daemonMode = 'healthy'
  })
  await check('desktop reconnect keeps navigation mounted through a second daemon failure', async () => {
    daemonMode = 'healthy'
    await navigate('/')
    await wait(workspace)
    daemonMode = 'down'
    await evalPage(`(async () => {
      window.sidebarBeforeReconnect = document.querySelector('.sidebar')
      await window.fixtureDaemon({ url: location.origin + '/__fixture', token: 'replacement-fixture' })
      await window.fixtureDaemon({ error: { kind: 'stopped', text: 'Fixture daemon stopped' } })
    })()`)
    await wait(`document.body.innerText.includes('Fixture daemon stopped')`)
    assert.equal(await evalPage(workspace), true)
    assert.equal(await evalPage("window.sidebarBeforeReconnect === document.querySelector('.sidebar')"), true)
    daemonMode = 'healthy'
    await evalPage("window.fixtureDaemon({ url: location.origin + '/__fixture', token: 'fixture-only' })")
    await wait(`${workspace} && document.body.innerText.includes('Polish the chat composer')`)
  })
  await check('Android drawer shows synced chats from three computers while one project catalog retries', async () => {
    phoneProjects = 'failed'
    try {
      await evalPage("localStorage.setItem('openremote-sidebar-style', 'project')")
      await send('Emulation.setDeviceMetricsOverride', {
        width: 390, height: 844, deviceScaleFactor: 1, mobile: true,
      })
      await navigate('/', '', '&mobile')
      await wait(visible('[aria-label="Open the sidebar"]'))
      await evalPage(`void document.querySelector('[aria-label="Open the sidebar"]').click()`)
      const showsChat = (title) =>
        `document.querySelector('.sidebar')?.innerText.includes(${JSON.stringify(title)})`
      await wait(showsChat('desktop project chat'))
      assert.equal(await evalPage(showsChat('Private chat should not appear')), false)
      await wait(showsChat('laptop project chat'))
      assert.equal(await evalPage(showsChat('Unfiled chat 19')), true, 'The unified list must not hide older chats behind pages')
      const inProject = (id) =>
        `document.querySelector('[data-project-machine="${id}"]')?.innerText.includes('${id} project chat')`
      await wait(inProject('desktop'))
      await wait(inProject('workstation'))
      await wait("document.querySelector('[data-machine-head=laptop]')?.innerText.includes('Reconnecting')")
      await wait(showsChat('Could not load its projects. Retrying'))
      assert.equal(await evalPage("Boolean(document.querySelector('[data-project-machine=laptop]'))"), false)
      phoneProjects = 'healthy'
      await wait(inProject('laptop'))
      for (const id of ['desktop', 'laptop', 'workstation']) {
        assert.equal(await evalPage(`document.querySelector('[data-project-machine="${id}"]').innerText.match(/project chat/g)?.length`), 1)
      }
      await evalPage("document.querySelector('.sb-search-launch').click()")
      await wait(visible('.kb-palette'))
      await send('Input.insertText', { text: 'Private chat should not appear' })
      await wait(visible('.kb-empty'))
      assert.equal(await evalPage("Boolean(document.querySelector('.kb-item.cursor'))"), false)
      await evalPage("history.back(); void 0")
      await wait("!document.querySelector('.kb-palette') && document.querySelector('.app-frame').dataset.drawer === 'open'")
      // The shortcut also has to seed a fresh composer, not just a mounted one.
      await evalPage("void document.querySelector('[data-chat-row=desktop]').click()")
      await wait(visible('[aria-label="Open the sidebar"]'))
      await evalPage(`void document.querySelector('[aria-label="Open the sidebar"]').click()`)
      await evalPage("void document.querySelector('[data-project-machine=workstation] .sb-project-new').click()")
      await wait("document.querySelector('main')?.innerText.includes('Shared Project') && document.querySelector('main')?.innerText.includes('WORKSTATION')")
    } finally {
      phoneProjects = null
      await evalPage("localStorage.removeItem('openremote-sidebar-style')")
      await send('Emulation.clearDeviceMetricsOverride')
    }
  })
} finally {
  ws?.close()
  browser.kill()
  backend.close()
  await server.close()
  await browserClosed
  await rm(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 })
}
