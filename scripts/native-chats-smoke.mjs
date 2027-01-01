// Scratch Windows/Chromium gate for the live native chat route. No provider turns.
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import { appendFile, mkdir, mkdtemp, readFile, realpath, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { basename, dirname, join, resolve } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import { performance } from 'node:perf_hooks'
import react from '@vitejs/plugin-react'
import { createServer } from 'vite'
import { featureViews } from '../vite.features.js'

const [daemonBin, chromeBin, artifacts] = process.argv.slice(2)
assert.ok(daemonBin && chromeBin, 'Pass the daemon and Chromium paths, then an optional screenshot directory.')
const scratch = await mkdtemp(join(tmpdir(), 'rma-native-smoke-'))
const data = join(scratch, 'rma')
const claude = join(scratch, 'claude')
const codex = join(scratch, 'codex')
const projects = join(claude, 'projects', 'scratch')
const rollouts = join(codex, 'sessions', '2026', '12', '09')
await Promise.all([data, projects, rollouts].map((dir) => mkdir(dir, { recursive: true })))
const token = 'fixture-local-token'
await writeFile(join(data, 'token'), token)
const nativeId = (n) => '01910111-0000-7000-8000-' + String(n).padStart(12, '0')
const claudeFile = (n) => join(projects, nativeId(n) + '.jsonl')
const claudeRecord = (n, role, text) => JSON.stringify({
  type: role, sessionId: nativeId(n), cwd: 'C:/Scratch/Atlas', message: { role, content: text },
}) + '\n'
const old = Array.from({ length: 38 }, (_, i) => claudeRecord(0, 'assistant', 'Earlier reply ' + i + '. ' + 'This paragraph makes the transcript scroll. '.repeat(5))).join('')
await writeFile(claudeFile(0), claudeRecord(0, 'user', 'Atlas: chart export') + old)
for (let i = 2; i <= 1000; i += 30) {
  await Promise.all(Array.from({ length: Math.min(30, 1001 - i) }, (_, offset) =>
    writeFile(claudeFile(i + offset), claudeRecord(i + offset, 'user', 'Scratch chat ' + (i + offset)))))
}
const codexPath = join(rollouts, 'rollout-2026-12-09T13-00-00-' + nativeId(1) + '.jsonl')
await writeFile(codexPath, [
  { type: 'session_meta', payload: { id: nativeId(1), source: 'appServer', cwd: 'C:/Scratch/Tides' } },
  { type: 'response_item', payload: { type: 'message', role: 'user', content: [{ type: 'input_text', text: 'Tides: fix the chart legend' }] } },
].map((value) => JSON.stringify(value) + '\n').join(''))
let daemon
let browser
let server
let ws
let output = ''
async function until(check, label, timeout = 8000) {
  const deadline = performance.now() + timeout
  for (;;) {
    const result = await check()
    if (result) return result
    assert.ok(performance.now() < deadline, label)
    await sleep(20)
  }
}
try {
  daemon = spawn(daemonBin, [], {
    env: { ...process.env, RMA_DATA_DIR: data, CLAUDE_CONFIG_DIR: claude, CODEX_HOME: codex,
      OPENREMOTE_CLOUD_API: 'http://127.0.0.1:9', OPENREMOTE_AUTH_ISSUER: 'http://127.0.0.1:9' },
    windowsHide: true, stdio: ['pipe', 'pipe', 'inherit'],
  })
  daemon.stdout.setEncoding('utf8').on('data', (chunk) => { output += chunk })
  const addr = await until(() => /READY (127\.0\.0\.1:\d+)/.exec(output)?.[1], 'Daemon not ready')
  server = await createServer({ configFile: false, plugins: [{
    name: 'native-chat-fixture',
    transformIndexHtml: { order: 'pre', handler: () => [{
      tag: 'script', attrs: { type: 'module' }, injectTo: 'head-prepend', children: [
        "import { mockIPC, mockWindows } from '@tauri-apps/api/mocks'",
        "mockWindows('main')",
        "localStorage.setItem('openremote-onboarded', '1')",
        'const capturedFetch = window.fetch.bind(window)',
        'const catalogReady = new Promise(resolve => { window.releaseCatalog = resolve })',
        'window.fetch = async (url, options) => { if (String(url).includes("/native-chats?")) await catalogReady; return capturedFetch(url, options) }',
        'mockIPC(cmd => cmd === "daemon_info" ? ' + JSON.stringify({ url: 'http://' + addr, token }) + ' : null, {shouldMockEvents:true})',
      ].join('\n'),
    }] },
  }, featureViews(), react()],
  optimizeDeps: { entries: ['index.html'], include: ['@tauri-apps/api/mocks'] },
  cacheDir: join(scratch, 'vite-cache'),
  server: { host: '127.0.0.1', port: 0, hmr: false, watch: null, forwardConsole: false,
    fs: { allow: [process.cwd(), await realpath('node_modules')] } },
  })
  await server.listen()
  const profile = join(scratch, 'browser')
  browser = spawn(chromeBin, ['--headless', '--disable-gpu', '--disable-background-networking',
    '--disable-extensions', '--no-proxy-server', '--no-first-run', '--no-default-browser-check',
    '--remote-debugging-port=0', '--user-data-dir=' + profile, 'about:blank'],
  { stdio: 'ignore', windowsHide: true })
  const port = await until(async () => {
    try { return (await readFile(join(profile, 'DevToolsActivePort'), 'utf8')).split(/\r?\n/)[0] }
    catch { return null }
  }, 'Browser did not start', 20000)
  const target = await fetch('http://127.0.0.1:' + port + '/json/new?about:blank', { method: 'PUT' }).then((response) => response.json())
  ws = new WebSocket(target.webSocketDebuggerUrl)
  await Promise.race([once(ws, 'open'), sleep(5000).then(() => { throw Error('DevTools did not connect') })])
  const pending = new Map()
  let sequence = 0
  ws.addEventListener('message', ({ data }) => {
    const reply = JSON.parse(data)
    pending.get(reply.id)?.(reply)
  })
  const cdp = (method, params = {}) => new Promise((resolve, reject) => {
    const id = ++sequence
    const timeout = setTimeout(() => { pending.delete(id); reject(Error(method + ' timed out')) }, 8000)
    pending.set(id, ({ result, error }) => {
      pending.delete(id)
      clearTimeout(timeout)
      if (error) reject(Error(error.message))
      else resolve(result)
    })
    ws.send(JSON.stringify({ id, method, params }))
  })
  const evaluate = async (expression) => {
    const { result, exceptionDetails } = await cdp('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true })
    assert.ok(!exceptionDetails, result.description)
    return result.value
  }
  const wait = (expression, reason = expression) => until(() => evaluate(expression), reason, 15000)
  const device = (width, height) => cdp('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false })
  const capture = async (name) => {
    if (!artifacts) return
    await mkdir(artifacts, { recursive: true })
    const { data } = await cdp('Page.captureScreenshot', { format: 'png' })
    await writeFile(join(artifacts, name + '.png'), Buffer.from(data, 'base64'))
  }
  const clickWords = (text) => evaluate('Array.from(document.querySelectorAll("button")).find(b=>b.textContent.includes(' + JSON.stringify(text) + '))?.click()')
  const search = (phrase) => evaluate([
    '(() => { const el = document.querySelector("[role=dialog] input[aria-label]");',
    'Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(el,' + JSON.stringify(phrase) + ');',
    'el.dispatchEvent(new Event("input",{bubbles:true})); })()',
  ].join(''))
  const findChat = async (title) => {
    await evaluate('document.querySelector(".sb-search-launch").click()')
    await wait('Boolean(document.querySelector("[role=dialog] input[aria-label]"))')
    await search(title)
    const result = 'Array.from(document.querySelectorAll(".kb-group[aria-label=Chats] button")).find(el=>el.textContent.includes(' + JSON.stringify(title) + '))'
    await wait('Boolean(' + result + ')')
    await evaluate(result + '.click()')
    await wait('document.querySelector(".oc .chatview")?.textContent.includes(' + JSON.stringify(title) + ')')
  }
  await device(1240, 820)
  await cdp('Page.navigate', { url: 'http://127.0.0.1:' + server.httpServer.address().port + '/#new' })
  await wait('Boolean(document.querySelector(".sb-projects-head"))', 'The existing Chats list did not render')
  const chatHeader = () => evaluate('document.querySelector(".sb-projects-head").getBoundingClientRect().y')
  const before = await chatHeader()
  await evaluate('window.releaseCatalog()')
  await wait('Boolean(document.querySelector(".sb-existing-history button"))')
  assert.equal(await chatHeader(), before, 'Delayed opt-in moved the existing Chats heading')
  assert.equal(await evaluate('Array.from(document.querySelectorAll(".sidebar .side-tile")).some(el=>el.textContent.trim()==="App chats")'), false)
  await capture('unified-history-opt-in')
  await clickWords('Show past chats')
  await wait('Boolean(document.querySelector(".sidebar .chat-row[data-chat-row^=native-]"))', 'Existing Chats list did not include native history')
  await findChat('Tides: fix the chart legend')
  await wait('document.querySelector(".oc [data-search-message]")?.textContent.includes("Tides: fix")')
  await findChat('Atlas: chart export')
  await wait('document.querySelectorAll(".oc [data-search-message]").length === 39')
  const appendAndWait = async (i) => {
    const marker = 'New saved reply ' + i
    await appendFile(claudeFile(0), claudeRecord(0, 'assistant', marker))
    const start = performance.now()
    await wait('Array.from(document.querySelectorAll(".oc [data-search-message]")).some(el=>el.textContent.includes(' + JSON.stringify(marker) + '))')
    return performance.now() - start
  }
  const times = []
  await evaluate('document.querySelector(".oc .cv-scroll").scrollTop = 150')
  await sleep(50)
  times.push(await appendAndWait(0))
  assert.equal(await evaluate('document.querySelector(".oc .cv-scroll").scrollTop'), 150, 'Live message displaced the reader')
  await capture('unified-history-reading')
  await evaluate('(() => { const el = document.querySelector(".oc .cv-scroll"); el.scrollTop = el.scrollHeight })()')
  for (let i = 1; i <= 20; i += 1) times.push(await appendAndWait(i))
  times.sort((a, b) => a - b)
  const p95 = Math.round(times[Math.ceil(times.length * .95) - 1])
  console.log('Saved-record-to-console p95:', p95 + 'ms', '(' + times.length + ' updates, 1,001 session files)')
  assert.ok(p95 < 1000, 'Warm update after persistence exceeded 1s p95')
  await device(510, 360)
  await wait('innerWidth === 510 && document.querySelector(".oc .cv-scroll")?.clientHeight > 100', 'Compact transcript was clipped')
  await capture('unified-history-compact')
  await device(1240, 820)
  await wait('Boolean(document.querySelector(".sidebar .chat-row[data-chat-row^=native-]")?.getClientRects().length)')
  await writeFile(claudeFile(1005), claudeRecord(1005, 'user', 'Atlas: chart companion'))
  await wait('Array.from(document.querySelectorAll(".sidebar .chat-row")).some(el=>el.textContent.includes("Atlas: chart companion"))')
  await findChat('Atlas: chart companion')
  console.log('PASS: one Chats list and search, one-action opt-in, Codex and Claude history, live saved messages, stable reading position, compact layout, and newly discovered chats')

} finally {
  ws?.close()
  const stop = async (child) => {
    if (!child || child.exitCode !== null) return
    const closed = once(child, 'close')
    child.kill()
    await Promise.race([closed, sleep(3000)]).catch(() => {})
  }
  await Promise.all([stop(browser), stop(daemon), server?.close()])
  const base = resolve(tmpdir())
  assert.equal(dirname(resolve(scratch)), base)
  assert.ok(basename(scratch).startsWith('rma-native-smoke-'))
  await rm(scratch, { recursive: true, force: true, maxRetries: 6 }).catch(() => {})
}
