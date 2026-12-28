// Starts the real app on a virtual Linux screen and uses it the way a person
// does: drags the window's edges, opens a page in the browser, opens a menu
// over it, searches it, and holds a chat with OpenCode. The model is a
// stand-in on this machine, so nothing is asked of a real one.
//
//   node scripts/linux-smoke.mjs <app> <opencode> <pictures folder>
//
// Needs Xvfb, openbox, xdotool, xwd and dbus-run-session. It writes a picture
// after each step and ends with exit code 1 when something did not work.

import { spawn, spawnSync } from 'node:child_process'
import { appendFileSync, chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import { crc32, deflateSync } from 'node:zlib'

const [app, opencode, pictures] = process.argv.slice(2).map((path) => resolve(path))
if (!pictures) {
  console.error('usage: node scripts/linux-smoke.mjs <app> <opencode> <pictures folder>')
  process.exit(2)
}
mkdirSync(pictures, { recursive: true })

const home = mkdtempSync(join(tmpdir(), 'rma-smoke-'))
const running = []
const failures = []

function check(name, ok, detail = '') {
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${detail ? ` - ${detail}` : ''}`)
  if (!ok) failures.push(name)
}

async function until(what, probe, seconds = 30) {
  const end = Date.now() + seconds * 1000
  let last
  while (Date.now() < end) {
    last = await probe()
    if (last) return last
    await sleep(200)
  }
  throw new Error(`${what}: not within ${seconds} seconds`)
}

// ---- what the app talks to ----

const PAGE_COLOR = [0xcf, 0xe8, 0xff]
const asked = []
const site = createServer((req, res) => {
  asked.push(req.url)
  res.setHeader('content-type', 'text/html')
  res.end(`<!doctype html><title>Page</title><body style="margin:40px;font:28px sans-serif;background:rgb(${PAGE_COLOR})">
    <h1>A page</h1><p>needle and needle</p>
    <script>addEventListener('resize', () => fetch('/resized'))</script>`)
})

const ANSWER = 'Hello from the stand-in model.'
const model = createServer((req, res) => {
  if (req.method === 'GET') return res.end(JSON.stringify({ object: 'list', data: [{ id: 'stand-in', object: 'model' }] }))
  req.resume()
  req.on('end', () => {
    res.setHeader('content-type', 'text/event-stream')
    const say = (delta, finish_reason = null) =>
      res.write(`data: ${JSON.stringify({ id: 'c', object: 'chat.completion.chunk', created: 1, model: 'stand-in', choices: [{ index: 0, delta, finish_reason }] })}\n\n`)
    say({ role: 'assistant', content: '' })
    for (const word of ANSWER.split(/(?<= )/)) say({ content: word })
    say({}, 'stop')
    res.end('data: [DONE]\n\n')
  })
})
const listen = (server) => new Promise((done) => server.listen(0, '127.0.0.1', () => done(server.address().port)))

// ---- the screen ----

const env = {
  ...process.env,
  HOME: home,
  XDG_RUNTIME_DIR: join(home, 'run'),
  XDG_CONFIG_HOME: join(home, '.config'),
  XDG_DATA_HOME: join(home, '.local/share'),
  XDG_STATE_HOME: join(home, '.local/state'),
  XDG_CACHE_HOME: join(home, '.cache'),
  PATH: `${join(home, 'bin')}:${process.env.PATH}`,
  GDK_BACKEND: 'x11',
  LIBGL_ALWAYS_SOFTWARE: '1',
}
delete env.WAYLAND_DISPLAY

function start(command, args, log) {
  const child = spawn(command, args, { env, detached: true, stdio: ['ignore', 'pipe', 'pipe', 'pipe'] })
  running.push(child)
  child.on('error', (error) => {
    console.error(`${command}: ${error.message}`)
    process.exitCode = 1
  })
  const file = join(pictures, `${log}.log`)
  writeFileSync(file, '')
  for (const stream of [child.stdout, child.stderr]) stream.on('data', (data) => appendFileSync(file, data))
  return child
}

const x = (...args) => spawnSync('xdotool', args.map(String), { env, encoding: 'utf8' }).stdout.trim()

function geometry(id) {
  const said = Object.fromEntries(x('getwindowgeometry', '--shell', id).split('\n').map((line) => line.split('=')))
  return { x: +said.X, y: +said.Y, width: +said.WIDTH, height: +said.HEIGHT }
}

/// The app's window. The search also finds small helper windows.
function mainWindow() {
  return x('search', '--onlyvisible', '--class', 'openremote').split('\n').filter(Boolean)
    .find((id) => geometry(id).width > 300)
}

async function drag(from, to) {
  x('mousemove', from[0], from[1])
  await sleep(300)
  x('mousedown', 1)
  for (let step = 1; step <= 5; step += 1) {
    await sleep(60)
    x('mousemove', Math.round(from[0] + ((to[0] - from[0]) * step) / 5), Math.round(from[1] + ((to[1] - from[1]) * step) / 5))
  }
  await sleep(100)
  x('mouseup', 1)
  await sleep(700)
}

async function click(at) {
  x('mousemove', ...at)
  await sleep(300)
  x('click', 1)
  await sleep(300)
}

/// The whole screen as RGB. Kept as a PNG under `name` when it has one.
function look(name) {
  const dump = spawnSync('xwd', ['-root', '-silent'], { env, maxBuffer: 64 * 1024 * 1024 }).stdout
  const word = (n) => dump.readUInt32BE(n * 4)
  const [width, height, step, stride] = [word(4), word(5), word(11) / 8, word(12)]
  const start = word(0) + word(19) * 12
  const rows = Buffer.alloc((width * 3 + 1) * height)
  for (let y = 0; y < height; y += 1) {
    let to = y * (width * 3 + 1) + 1
    let from = start + y * stride
    for (let column = 0; column < width; column += 1, from += step) {
      rows[to++] = dump[from + 2]
      rows[to++] = dump[from + 1]
      rows[to++] = dump[from]
    }
  }
  if (name) {
    const chunk = (type, data) => {
      const body = Buffer.concat([Buffer.from(type), data])
      const out = Buffer.alloc(body.length + 8)
      out.writeUInt32BE(data.length, 0)
      body.copy(out, 4)
      out.writeUInt32BE(crc32(body), body.length + 4)
      return out
    }
    const head = Buffer.alloc(13)
    head.writeUInt32BE(width, 0)
    head.writeUInt32BE(height, 4)
    head.set([8, 2, 0, 0, 0], 8)
    writeFileSync(join(pictures, `${name}.png`), Buffer.concat([
      Buffer.from('\x89PNG\r\n\x1a\n', 'latin1'), chunk('IHDR', head), chunk('IDAT', deflateSync(rows)), chunk('IEND', Buffer.alloc(0)),
    ]))
  }
  return { width, height, at: (column, y) => rows.subarray(y * (width * 3 + 1) + 1 + column * 3, y * (width * 3 + 1) + 4 + column * 3) }
}

/// How much of the screen shows the page's own color.
function pageArea(screen) {
  let count = 0
  for (let y = 0; y < screen.height; y += 2) {
    for (let column = 0; column < screen.width; column += 2) {
      if (screen.at(column, y).every((value, i) => Math.abs(value - PAGE_COLOR[i]) < 6)) count += 4
    }
  }
  return count
}

/// The middle of the welcome screen's button: the only light area this wide.
function lightButton(screen) {
  const rows = []
  for (let y = 0; y < screen.height; y += 1) {
    let run = 0
    for (let column = 0; column < screen.width; column += 1) {
      run = screen.at(column, y).every((value) => value > 185) ? run + 1 : 0
      if (run === 100) {
        rows.push([column - 50, y])
        break
      }
    }
  }
  return rows.length > 5 ? rows[Math.floor(rows.length / 2)] : null
}

// ---- the checks ----

async function resizes(id, where) {
  for (const [edge, dx, dy] of [['right edge', -80, 0], ['bottom edge', 0, -60], ['corner', 60, 40]]) {
    const before = geometry(id)
    const from = [
      before.x + (dx ? before.width - 2 : Math.round(before.width * 0.8)),
      before.y + (dy ? before.height - 2 : Math.round(before.height / 2)),
    ]
    await drag(from, [from[0] + dx, from[1] + dy])
    const after = geometry(id)
    const [wider, taller] = [after.width - before.width, after.height - before.height]
    check(`${edge} resizes the window ${where}`, Math.abs(wider - dx) <= 4 && Math.abs(taller - dy) <= 4, `${wider} x ${taller}, dragged ${dx} x ${dy}`)
  }
}

async function chat() {
  const folder = join(home, '.openremote')
  const { port } = JSON.parse(readFileSync(join(folder, 'daemon.json'), 'utf8'))
  const token = readFileSync(join(folder, 'token'), 'utf8').trim()
  const call = async (method, path, body) => {
    const answer = await fetch(`http://127.0.0.1:${port}${path}`, {
      method,
      headers: { authorization: `Bearer ${token}`, 'content-type': 'application/json' },
      body: body && JSON.stringify(body),
    })
    const text = await answer.text()
    if (!answer.ok) throw new Error(`${method} ${path}: ${answer.status} ${text}`)
    return JSON.parse(text)
  }
  const workspace = join(home, 'work')
  mkdirSync(workspace)
  const { id } = await call('POST', '/sessions', { request_id: 'smoke-chat', harness: 'opencode', workspace, model: 'standin/stand-in' })
  const session = await until('OpenCode starts', async () => {
    const now = await call('GET', `/sessions/${id}`)
    return (now.harness_session_ref || now.status === 'failed') && now
  }, 60)
  check('OpenCode starts for a chat', session.status !== 'failed', session.last_error ?? session.status)
  if (session.status === 'failed') return
  await call('POST', `/sessions/${id}/prompts`, { request_id: 'smoke-hi', text: 'hi' })
  const done = await until('the chat answers', async () => {
    const now = await call('GET', `/sessions/${id}`)
    return (now.status === 'failed' || (now.status === 'idle' && now.next_turn > 0)) && now
  }, 60)
  const said = JSON.stringify(await call('GET', `/sessions/${id}/history`))
  check('the chat answers', done.status === 'idle' && said.includes(ANSWER), done.last_error ?? done.status)
}

async function run() {
  const [sitePort, modelPort] = await Promise.all([listen(site), listen(model)])
  for (const folder of ['run', 'bin', '.config/opencode']) mkdirSync(join(home, folder), { recursive: true })
  chmodSync(join(home, 'run'), 0o700)
  symlinkSync(opencode, join(home, 'bin/opencode'))
  writeFileSync(join(home, '.config/opencode/opencode.json'), JSON.stringify({
    model: 'standin/stand-in',
    small_model: 'standin/stand-in',
    provider: {
      standin: {
        npm: '@ai-sdk/openai-compatible',
        name: 'Stand-in',
        options: { baseURL: `http://127.0.0.1:${modelPort}/v1`, apiKey: 'none' },
        models: { 'stand-in': { name: 'Stand-in' } },
      },
    },
  }))

  // Xvfb picks a free display and says which on its fourth channel.
  const screen = start('Xvfb', ['-displayfd', '3', '-screen', '0', '1600x1000x24', '-nolisten', 'tcp'], 'xvfb')
  env.DISPLAY = await new Promise((done, failed) => {
    screen.stdio[3].on('data', (data) => done(`:${String(data).trim()}`))
    screen.on('exit', () => failed(new Error('Xvfb did not start')))
  })
  start('openbox', [], 'openbox')
  const shell = start('dbus-run-session', ['--', app], 'app')
  const ended = new Promise((done) => shell.on('exit', done))

  const id = await until('the window opens', mainWindow, 60)
  const button = await until('the welcome screen shows', () => lightButton(look()), 60)
  await sleep(1500)
  look('1-welcome')
  await resizes(id, 'without a page')
  await click(lightButton(look()) ?? button)
  await sleep(3000)
  look('2-new-chat')

  x('key', 'ctrl+shift+b')
  await sleep(2000)
  x('key', 'ctrl+l')
  await sleep(500)
  x('type', `http://127.0.0.1:${sitePort}/page`)
  x('key', 'Return')
  await until('the browser asks for the page', () => asked.includes('/page'))
  await until('the page shows', () => pageArea(look()) > 100_000)
  look('3-page')
  await resizes(id, 'over a page')
  check('the page follows the window', asked.includes('/resized'))

  // From here the keyboard is the page's, and RMA's keys have to work anyway.
  const box = geometry(id)
  const inPage = [box.x + box.width - 200, box.y + box.height - 120]
  await click(inPage)
  const clear = pageArea(look())
  x('key', 'ctrl+j')
  await sleep(1500)
  const covered = pageArea(look('4-menu-over-page'))
  check('a menu shows above the page', covered < clear - 10_000 && covered > clear / 4, `${clear} to ${covered} pixels of the page in view`)
  x('key', 'Escape')
  await sleep(1000)

  await click(inPage)
  x('key', 'ctrl+f')
  await sleep(800)
  x('type', 'needle')
  await sleep(1500)
  const found = look('5-find')
  let yellow = 0
  for (let y = 0; y < found.height; y += 1) {
    for (let column = 0; column < found.width; column += 1) {
      const [red, green, blue] = found.at(column, y)
      if (red > 240 && green > 240 && blue < 40) yellow += 1
    }
  }
  check('what is typed after Ctrl+F is found in the page', yellow > 500, `${yellow} marked pixels`)

  await chat()
  await sleep(1500)
  look('6-chat')

  // This desktop shows no tray icon, so closing the window has to end the app.
  const last = geometry(id)
  await click([last.x + last.width - 22, last.y + 18])
  const quit = await Promise.race([ended.then(() => true), sleep(15_000, false)])
  look('7-closed')
  check('closing the window ends the app where no tray icon shows', quit)
}

let problem = null
try {
  await run()
} catch (error) {
  problem = error
  if (env.DISPLAY) look('stopped-here')
}
for (const child of running.reverse()) {
  try {
    process.kill(-child.pid, 'SIGTERM')
  } catch {
    // Already gone.
  }
}
site.close()
model.close()
await sleep(1000)
if (existsSync(home)) rmSync(home, { recursive: true, force: true, maxRetries: 5 })
if (problem) console.error(`FAIL ${problem.message}`)
if (problem || failures.length) {
  console.error(`${failures.length + (problem ? 1 : 0)} of the checks did not pass. Pictures and logs: ${pictures}`)
  process.exit(1)
}
console.log('Everything passed.')
process.exit(0)
