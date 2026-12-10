// Exercise the real Kilo CLI through the RMA daemon, with no account or paid model.
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import { mkdtemp, mkdir, readFile, rm, writeFile } from 'node:fs/promises'
import { createServer } from 'node:http'
import { homedir, tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { createInterface } from 'node:readline'

const ext = process.platform === 'win32' ? '.exe' : ''
const daemonBin = resolve(process.argv[2] ?? join(process.env.CARGO_TARGET_DIR ?? 'daemon/target', 'debug', 'openremote-daemon' + ext))
const kiloBin = resolve(process.argv[3] ?? join(homedir(), '.kilo', 'bin', 'kilo' + ext))
const dir = await mkdtemp(join(tmpdir(), 'rma-kilo-check-'))
const workspace = join(dir, 'workspace')
const configDir = join(dir, 'config')
const data = join(dir, 'rma')
const modelsSeen = []
const imagesSeen = []
const stub = createServer(async (req, res) => {
  if (req.method !== 'POST' || req.url !== '/v1/chat/completions') {
    res.writeHead(404).end()
    return
  }
  let body = ''
  for await (const chunk of req) body += chunk
  const { model, messages } = JSON.parse(body)
  modelsSeen.push(model)
  imagesSeen.push(messages.some(m => Array.isArray(m.content) && m.content.some(p => p.type === 'image_url')))
  res.writeHead(200, { 'Content-Type': 'text/event-stream' })
  const write = (delta, finish_reason = null) => res.write('data: ' + JSON.stringify({
    id: 'loopback-reply', object: 'chat.completion.chunk', created: 1, model,
    choices: [{ index: 0, delta, finish_reason }],
  }) + '\n\n')
  write({ role: 'assistant', content: 'Kilo loopback reply ' + model })
  write({}, 'stop')
  res.end('data: [DONE]\n\n')
})
let child
const log = []
try {
  stub.listen(0, '127.0.0.1')
  await once(stub, 'listening')
  const baseURL = 'http://127.0.0.1:' + stub.address().port + '/v1'
  await Promise.all([workspace, join(configDir, 'kilo')].map(p => mkdir(p, { recursive: true })))
  await writeFile(join(configDir, 'kilo', 'kilo.json'), JSON.stringify({
    model: 'fixture/first',
    small_model: 'fixture/first',
    enabled_providers: ['fixture'],
    autoupdate: false,
    provider: {
      fixture: {
        npm: '@ai-sdk/openai-compatible',
        name: 'Loopback',
        options: { baseURL, apiKey: 'test-only' },
        models: {
          first: {
            name: 'Loopback First', reasoning: true, attachment: true,
            modalities: { input: ['text', 'image'], output: ['text'] },
            variants: { low: {}, high: {} },
          },
          second: {
            name: 'Loopback Second', attachment: true,
            modalities: { input: ['text', 'image'], output: ['text'] },
          },
        },
      },
    },
  }))

  const system = new Set(['path', 'pathext', 'systemroot', 'windir', 'temp', 'tmp',
    'programfiles', 'programfiles(x86)', 'programdata', 'comspec', 'systemdrive'])
  const env = {
    ...Object.fromEntries(Object.entries(process.env).filter(([k]) => system.has(k.toLowerCase()))),
    HOME: dir, USERPROFILE: dir, APPDATA: dir, LOCALAPPDATA: dir,
    XDG_CONFIG_HOME: configDir, XDG_DATA_HOME: join(dir, 'data'),
    XDG_CACHE_HOME: join(dir, 'cache'), XDG_STATE_HOME: join(dir, 'state'),
    OPENREMOTE_DATA_DIR: data, OPENREMOTE_KILO_PATH: kiloBin,
    OPENREMOTE_CLOUD_API: 'http://127.0.0.1:9/v1/openremote',
    OPENREMOTE_AUTH_ISSUER: 'http://127.0.0.1:9/v1/auth',
    KILO_TELEMETRY_LEVEL: 'off', KILO_DISABLE_AUTOUPDATE: '1',
    OPENCODE_DISABLE_MODELS_FETCH: '1', KILO_DISABLE_MODELS_FETCH: '1',
  }
  for (const app of ['CLAUDE', 'CODEX', 'GROK', 'PI', 'OPENCODE', 'AGY']) {
    env['OPENREMOTE_' + app + '_PATH'] = join(dir, 'uninstalled')
  }
  child = spawn(daemonBin, [], { env, cwd: workspace, windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'] })
  const closed = once(child, 'close')
  createInterface({ input: child.stderr }).on('line', line => {
    log.push(line)
    if (log.length > 20) log.shift()
  })
  const lines = createInterface({ input: child.stdout })
  const authority = await new Promise((done, fail) => {
    const timer = setTimeout(() => fail(Error('Daemon did not become ready')), 30000)
    const finish = (action, value) => { clearTimeout(timer); action(value) }
    lines.on('line', line => {
      if (line.startsWith('READY ')) finish(done, line.slice(6))
    })
    closed.then(() => finish(fail, Error('Daemon exited before becoming ready')), error => finish(fail, error))
  })
  const token = (await readFile(join(data, 'token'), 'utf8')).trim()
  let seq = 0
  const call = async (path, payload) => {
    const res = await fetch('http://' + authority + path, {
      method: payload ? 'POST' : 'GET',
      headers: { Authorization: 'Bearer ' + token, 'Content-Type': 'application/json' },
      body: payload ? JSON.stringify({ request_id: 'kilo-check-' + ++seq, ...payload }) : undefined,
      signal: AbortSignal.timeout(45000),
    })
    const value = await res.json()
    assert.ok(res.ok, path + ' returned ' + res.status + ': ' + JSON.stringify(value))
    return value
  }
  const { harnesses } = await call('/capabilities')
  const kilo = harnesses.find(app => app.id === 'kilo')
  assert.ok(kilo.available && kilo.honors.attachments)
  assert.ok(kilo.permission_modes.some(mode => mode.w === 'ask' && mode.native))
  const models = await call('/harnesses/kilo/models')
  const first = models.find(model => model.model === 'fixture/first')
  assert.equal(first?.display_name, 'Loopback First')
  assert.deepEqual(new Set(first.reasoning_efforts), new Set(['high', 'low']))
  assert.ok(models.some(model => model.model === 'fixture/second'))
  console.log('PASS Kilo ' + kilo.version + ': native model catalog, effort and capability flags')

  const chat = await call('/sessions', {
    harness: 'kilo', workspace, permission_mode: 'ask',
  })
  const path = '/sessions/' + chat.id
  const waitForIdle = async (turns = 0) => {
    for (let i = 0; i < 160; i++) {
      const session = await call(path)
      assert.notEqual(session.status, 'failed', session.last_error ?? 'Kilo session failed')
      if (session.status === 'idle' && session.next_turn >= turns) return session
      await new Promise(resolve => setTimeout(resolve, 250))
    }
    throw Error('Kilo session did not settle')
  }
  const started = await waitForIdle()
  assert.equal(started.model, 'fixture/first', 'use Kilo config without pinning a catalog row')
  assert.equal(started.permission_mode, 'ask')
  await call(path + '/settings', { effort: 'high' })
  await call(path + '/prompts', {
    text: 'Reply with a short fixture message.',
    attachments: [{
      kind: 'image', mime: 'image/png',
      data: 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC',
    }],
  })
  await waitForIdle(1)
  assert.ok(modelsSeen.includes('first'), 'the configured default ran the turn')
  assert.ok(imagesSeen.includes(true), 'the image reached the provider')
  await call(path + '/settings', { model: 'fixture/second' })
  assert.equal((await call(path)).effort ?? null, null, 'model switch clears the previous effort')
  await call(path + '/stop', {})
  await call(path + '/resume', {})
  assert.equal((await waitForIdle(1)).harness_session_ref, started.harness_session_ref)
  await call(path + '/prompts', { text: 'Reply with another short fixture message.' })
  await waitForIdle(2)
  assert.ok(modelsSeen.includes('second'), 'the switched model ran after resume')
  const { events } = await call(path + '/history')
  const replies = events.filter(event => event.type === 'message.added' && event.message.role === 'assistant')
  assert.deepEqual(replies.filter(event => event.message.text.startsWith('Kilo loopback reply')).map(event => event.message.text), [
    'Kilo loopback reply first', 'Kilo loopback reply second',
  ], 'both streamed replies persist once, without replay duplicates')
  assert.equal(events.filter(event => event.type === 'turn.completed' && event.coarse === 'completed').length, 2)
  await call(path + '/stop', {})
  console.log('PASS Kilo: configured default, native mode, live settings, image prompt, streamed replies and resume')
} catch (error) {
  if (log.length) console.error(log.join('\n'))
  throw error
} finally {
  if (child && child.exitCode === null && child.pid) {
    const closed = once(child, 'close')
    child.stdin.end()
    const kill = setTimeout(() => child.kill(), 5000)
    try { await closed } finally { clearTimeout(kill) }
  }
  stub.closeAllConnections()
  await new Promise(resolve => stub.close(resolve))
  await rm(dir, { recursive: true, force: true, maxRetries: 5 })
}
