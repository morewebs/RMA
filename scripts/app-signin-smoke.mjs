// Real dialog, with a stub login relay and no provider requests.
// With Vite running: node scripts/app-signin-smoke.mjs <Chrome or Edge path>
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'

const bin = process.argv[2]
assert.ok(bin, 'Pass the path to Chrome, Chromium or Edge')
const origin = process.env.OPENREMOTE_DEV_URL ?? 'http://127.0.0.1:5175'
const profile = await mkdtemp(join(tmpdir(), 'openremote-app-signin-'))
const browser = spawn(bin, [
  '--headless', '--disable-gpu', '--disable-background-networking', '--no-first-run',
  '--remote-debugging-port=0', `--user-data-dir=${profile}`, 'about:blank',
], { stdio: 'ignore' })
const closed = new Promise((resolve) => browser.once('close', resolve))
let launchError
browser.on('error', (error) => { launchError = error })
let ws
async function until(check, label) {
  const deadline = Date.now() + 10000
  for (;;) {
    const result = await check()
    if (result) return result
    assert.ok(Date.now() < deadline, label)
    await sleep(50)
  }
}
try {
  const port = await until(async () => {
    if (launchError) throw launchError
    return (await readFile(join(profile, 'DevToolsActivePort'), 'utf8').catch(() => '')).split(/\r?\n/)[0]
  }, 'Chromium did not start')
  const targets = await fetch(`http://127.0.0.1:${port}/json/list`).then((r) => r.json())
  ws = new WebSocket(targets.find((target) => target.type === 'page').webSocketDebuggerUrl)
  await new Promise((resolve, reject) => {
    ws.addEventListener('open', resolve, { once: true })
    ws.addEventListener('error', reject, { once: true })
  })
  let nextId = 0
  const pending = new Map()
  ws.addEventListener('message', ({ data }) => {
    const response = JSON.parse(data)
    pending.get(response.id)?.(response)
  })
  const send = async (method, params) => {
    const id = ++nextId
    const result = await new Promise((resolve, reject) => {
      const timeout = setTimeout(() => reject(new Error('Timed out: ' + method)), 10000)
      pending.set(id, (value) => { clearTimeout(timeout); resolve(value) })
      ws.send(JSON.stringify({ id, method, params }))
    }).finally(() => pending.delete(id))
    if (result.error) throw new Error(result.error.message)
    return result.result
  }
  const evaluate = async (expression) => {
    const response = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true })
    if (response.exceptionDetails) throw new Error(response.exceptionDetails.exception?.description)
    return response.result.value
  }
  // `opens` turns on "Open sign-in pages automatically" for the page it loads.
  const visit = async (query = '', { opens = false } = {}) => {
    const prefs = JSON.stringify(JSON.stringify({ open_sign_in_pages: opens }))
    if (await evaluate('location.origin') === new URL(origin).origin) await evaluate(`localStorage.setItem('openremote-prefs', ${prefs})`)
    const page = await send('Page.navigate', { url: origin + '/scripts/fixtures/app-signin.html' + query })
    assert.ok(!page.errorText, page.errorText)
    await until(() => evaluate('!!window.fixture?.setApp'), 'the fixture did not boot')
  }
  const click = (label) => evaluate(`
    [...document.querySelectorAll('button')].find((button) => button.textContent.trim() === ${JSON.stringify(label)}).click()
  `)
  const openCount = () => evaluate('fixture.calls.opens.length')
  const dialogText = () => evaluate('document.querySelector("[role=dialog]")?.textContent ?? ""')
  const start = (id, accountId) => evaluate(`fixture.setApp(${JSON.stringify({ id, accountId })})`)
  const beat = (view) => evaluate(`fixture.beat(${JSON.stringify(view)})`)
  const live = (lines) => ({ running: true, lines })
  const claude = 'https://claude.example.com/oauth/authorize?code_challenge=test'

  await visit()
  await start('claude')
  await until(() => evaluate('fixture.beat !== null'), 'the sign-in relay did not start')
  await beat(live(['Open ' + claude, 'Paste your authorization code:']))
  await until(async () => (await dialogText()).includes('Open browser'), 'the sign-in page was not offered')
  await sleep(150)
  assert.equal(await openCount(), 0, 'a browser must wait for a person to ask for it')
  await click('Copy link')
  assert.deepEqual(await evaluate('fixture.calls.copies'), [claude])
  assert.equal(await openCount(), 0, 'copying the link must not open a browser')

  await visit('', { opens: true })
  await start('claude')
  await until(() => evaluate('fixture.beat !== null'), 'the sign-in relay did not start')
  await beat(live(['Listening on http://localhost:38917', 'Open ' + claude, 'Paste your authorization code:']))
  await until(async () => await openCount() === 1, 'the setting did not open the sign-in page')
  await beat(live(['Open ' + claude, 'Paste your authorization code:', 'Waiting']))
  await sleep(150)
  assert.equal(await openCount(), 1, 'a repeated poll must not reopen the browser')
  assert.equal(await evaluate('fixture.calls.starts'), 1, 'StrictMode must not start a second login')
  await click('Copy link')
  assert.deepEqual(await evaluate('fixture.calls.copies'), [claude])
  await click('Open browser')
  await until(async () => await openCount() === 2, 'manual browser open failed')

  if (process.env.OPENREMOTE_SIGNIN_SCREENSHOT) {
    const { data } = await send('Page.captureScreenshot', { format: 'png' })
    await writeFile(process.env.OPENREMOTE_SIGNIN_SCREENSHOT, Buffer.from(data, 'base64'))
  }
  await beat({ ...live(['Open ' + claude]), running: false, done: { ok: false, text: 'login timed out after ten minutes' } })
  await until(async () => (await dialogText()).includes('Sign-in link expired'), 'timeout does not have a clear recovery state')
  assert.ok(!(await dialogText()).includes('Open browser'), 'an expired link must not remain actionable')
  await click('Try again')
  await until(async () => await evaluate('fixture.calls.starts') === 2, 'retry did not start a new login')
  await beat(live(['Open ' + claude]))
  await until(async () => await openCount() === 3, 'a new attempt did not open the page')
  await evaluate('fixture.setApp(null)')
  await until(async () => !(await dialogText()), 'dialog did not unmount')

  await start('codex', 'test-account')
  await until(async () => await evaluate('fixture.calls.starts') === 3, 'managed sign-in did not start')
  const codex = 'https://auth.openai.com/codex/device'
  await beat(live([codex, 'TEST-1234']))
  await until(async () => await openCount() === 4, 'managed account did not open its device URL')
  await click('Copy code')
  await click('Copy link')
  assert.deepEqual(await evaluate('fixture.calls.copies'), [claude, 'TEST-1234', codex])

  const typedMethods = JSON.stringify(['device_code', 'browser_oauth'])
  const planMethods = JSON.stringify(['device_code', 'browser_oauth', 'chatgpt_plan'])
  const browserOauth = 'https://auth.openai.com/oauth/authorize?response_type=code&redirect_uri=http%3A%2F%2Flocalhost%3A1455%2Fauth%2Fcallback'
  const planOauth = browserOauth.replace('/oauth/authorize', '/api/accounts/authorize').replace('localhost', '127.0.0.1')
  const modalAnchors = () => evaluate(`
    ['.si-brand', '.si-title', '.si-footer'].map((selector) => document.querySelector(selector).getBoundingClientRect().y)
  `)
  for (const size of [{ width: 1000, height: 680 }, { width: 320, height: 330 }]) {
    await send('Emulation.setDeviceMetricsOverride', { ...size, mobile: false, deviceScaleFactor: 1 })
    await visit()
    await evaluate(`fixture.setApp({ id: 'codex', signInMethods: ${typedMethods} })`)
    await until(async () => (await dialogText()).includes('Continue in browser'), 'Codex did not present both methods')
    assert.equal(await evaluate('fixture.calls.starts'), 0, 'choosing a method must precede launching the CLI')
    await click('Continue in browserUse a browser on this machine.')
    await until(() => evaluate('fixture.beat !== null'), 'browser login did not start')
    assert.deepEqual(await evaluate('fixture.calls.methods'), ['browser_oauth'])
    assert.ok(!(await dialogText()).includes('Cancel sign-in'), 'typed Stop must wait for a run receipt')
    await evaluate('Promise.all(document.querySelector(".si-modal").getAnimations().map((animation) => animation.finished)).then(() => true)')
    const before = await modalAnchors()
    await beat({ ...live([browserOauth, 'raw output']), method: 'browser_oauth', run_id: 'typed-fixture' })
    await until(async () => (await dialogText()).includes('Open browser'), 'browser handoff did not appear')
    assert.deepEqual(await modalAnchors(), before, 'the handoff must not move the mark, title, or footer')
    assert.equal(await openCount(), 0, 'browser login must wait for an explicit browser action')
    assert.ok(!(await dialogText()).includes('Sign-in details'), 'typed login must not expose raw output')
    await click('Open browser')
    await until(async () => await openCount() === 1, 'browser fallback did not open')
    await beat({ running: false, method: 'browser_oauth', run_id: 'typed-fixture', done: { ok: false, text: 'Sign-in cancelled.' } })
    await until(async () => (await dialogText()).includes('Sign-in canceled'), 'cancelled login was shown as an error')
    await click('Choose sign-in method')
    await click('Use a device codeEnter a one-time code in any browser.')
    await until(async () => await evaluate('fixture.calls.starts') === 2, 'retry did not allow switching to a device code')
    assert.deepEqual(await evaluate('fixture.calls.methods'), ['browser_oauth', 'device_code'])

    await visit()
    await evaluate(`fixture.setApp({ id: 'codex', signInMethods: ${planMethods}, allowNamedAccounts: true })`)
    await until(async () => (await dialogText()).includes('Continue with ChatGPT'), 'local Codex did not offer ChatGPT plan')
    await click('Continue with ChatGPTUse your ChatGPT plan for eligible Codex requests.')
    await until(async () => (await dialogText()).includes('Account name'), 'machine sign-in did not ask for a named profile')
    assert.equal(await evaluate('fixture.calls.starts'), 0)
    await evaluate(`{
      const input = document.querySelector('[role=dialog] input')
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(input, 'Personal plan')
      input.dispatchEvent(new Event('input', { bubbles: true }))
    }`)
    await click('Continue to sign-in')
    await until(() => evaluate('fixture.beat !== null'), 'named plan sign-in did not start')
    assert.deepEqual(await evaluate('fixture.calls.created'), [{ appId: 'codex', label: 'Personal plan' }])
    assert.deepEqual(await evaluate('fixture.calls.accounts'), [{ appId: 'codex', accountId: 'new-plan-account' }])
    assert.deepEqual(await evaluate('fixture.calls.methods'), ['chatgpt_plan'])
    await evaluate('Promise.all(document.querySelector(".si-modal").getAnimations().map((animation) => animation.finished)).then(() => true)')
    const planAnchors = await modalAnchors()
    await beat(live([planOauth + '&id_token_hint=SECRET', 'unexpected raw output']))
    await sleep(1000)
    assert.ok(!(await dialogText()).includes('Open browser'), 'a URL containing a retained token must not be actionable')
    assert.ok(!(await dialogText()).includes('SECRET'), 'tokens must not be rendered')
    await beat(live([planOauth, 'unexpected raw output']))
    await until(async () => (await dialogText()).includes('Open browser'), 'plan handoff did not appear')
    assert.deepEqual(await modalAnchors(), planAnchors, 'the plan handoff must not move the mark, title, or footer')
    assert.equal(await openCount(), 0, 'plan handoff must wait for an explicit browser action')
    assert.ok((await dialogText()).includes('Copy link'), 'the plan page can be opened in another browser here')
    await click('Open browser')
    await until(async () => await openCount() === 1, 'manual plan browser handoff did not open')
    await beat({ running: false, done: { ok: true } })
    await until(async () => !(await dialogText()).includes('Open browser'), 'the completed plan handoff stayed actionable')
    await click((await dialogText()).includes('Got it') ? 'Got it' : 'Done')
  }
  await send('Emulation.clearDeviceMetricsOverride', {})
  await visit('?web')
  await evaluate(`fixture.setApp({ id: 'codex', signInMethods: ${typedMethods}, deviceId: 'remote' })`)
  await until(() => evaluate('fixture.beat !== null'), 'remote Codex did not start device login')
  assert.deepEqual(await evaluate('fixture.calls.methods'), ['device_code'])
  assert.ok(!(await dialogText()).includes('Continue in browser'), 'remote console must not offer a loopback browser login')
  await visit('?web')
  await evaluate(`fixture.setApp({ id: 'codex', accountId: 'plan-account', authKind: 'chatgpt_plan', signInMethods: ${planMethods}, deviceId: 'remote' })`)
  await until(async () => (await dialogText()).includes('where it was added'), 'remote plan reconnect lacked an explanation')
  assert.equal(await evaluate('fixture.calls.starts'), 0, 'remote plan reconnect must not fall back to native sign-in')

  await visit()
  await evaluate(`fixture.setApp({ id: 'codex', accountId: 'native-account', signInMethods: ${planMethods} })`)
  await until(async () => (await dialogText()).includes('Continue in browser'), 'native account did not keep its normal methods')
  assert.ok(!(await dialogText()).includes('Continue with ChatGPT'), 'native reconnect must not change the account type')

  await visit('?web', { opens: true })
  await evaluate('fixture.blocked = true; fixture.copyBlocked = true')
  await start('grok')
  await until(() => evaluate('fixture.beat !== null'), 'web sign-in did not start')
  const grok = 'https://grok.example.com/device'
  await beat(live([grok]))
  await until(async () => (await dialogText()).includes('Couldn’t open'), 'blocked popup did not offer recovery')
  await click('Copy link')
  await until(() => evaluate('document.querySelector("input[readonly]")?.value'), 'clipboard failure did not show a selectable link')
  assert.equal(await evaluate('document.querySelector("input[readonly]").value'), grok)
  await evaluate('fixture.blocked = false')
  await click('Open browser')
  assert.deepEqual(await evaluate('fixture.calls.opens'), [grok])
  console.log('App sign-in smoke passed (legacy handoff, named ChatGPT plan handoff, stable desktop and compact anchors, remote and native reconnect isolation)')
} finally {
  ws?.close()
  browser.kill()
  await closed
  await rm(profile, { recursive: true, force: true, maxRetries: 6, retryDelay: 200 })
}
