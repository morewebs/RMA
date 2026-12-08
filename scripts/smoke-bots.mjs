// Run with npm run dev:mock and CHROME_BIN pointing at Chrome or Edge.
// If the mock preview uses OPENREMOTE_MOCK_PORT, pass the same value here.
// Uses a fresh browser profile. No real bots, daemon, or agents are touched.
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'

assert.ok(process.env.CHROME_BIN, 'Set CHROME_BIN to a Chromium browser executable')
const profile = await mkdtemp(join(tmpdir(), 'openremote-bots-smoke-'))
const url = `http://127.0.0.1:${process.env.OPENREMOTE_MOCK_PORT ?? 5176}/#bots`
const browser = spawn(process.env.CHROME_BIN, [
  '--headless=new', '--remote-debugging-port=0', '--no-first-run',
  '--disable-background-networking', '--window-size=900,760',
  `--user-data-dir=${profile}`, url,
], { stdio: 'ignore', windowsHide: true })
const exited = new Promise((resolve) => {
  browser.once('exit', resolve)
  browser.once('error', resolve)
})

async function until(read, message) {
  for (let i = 0; i < 100; i++) {
    const value = await read()
    if (value) return value
    await delay(80)
  }
  assert.fail(message)
}

let ws
try {
  const port = await until(
    () => readFile(join(profile, 'DevToolsActivePort'), 'utf8').then((s) => s.split('\n')[0], () => null),
    'Browser did not publish a DevTools port',
  )
  const origin = `http://127.0.0.1:${port}`
  const page = await until(async () => (await (await fetch(`${origin}/json/list`)).json())
    .find((target) => target.type === 'page' && target.url === url), 'Bots page did not open')
  ws = new WebSocket(page.webSocketDebuggerUrl)
  await new Promise((resolve, reject) => {
    ws.addEventListener('open', resolve, { once: true })
    ws.addEventListener('error', reject, { once: true })
  })
  let id = 0
  const send = (method, params = {}) => new Promise((resolve, reject) => {
    const messageId = ++id
    const onMessage = ({ data }) => {
      const dataMessage = JSON.parse(data)
      if (dataMessage.id !== messageId) return
      ws.removeEventListener('message', onMessage)
      if (dataMessage.error) reject(new Error(dataMessage.error.message))
      else resolve(dataMessage.result)
    }
    ws.addEventListener('message', onMessage)
    ws.send(JSON.stringify({ id: messageId, method, params }))
  })
  const evaluate = async (expression) => {
    const reply = await send('Runtime.evaluate', { expression, returnByValue: true })
    assert.ok(!reply.exceptionDetails, reply.exceptionDetails?.exception?.description)
    return reply.result.value
  }
  const click = async (query) => {
    const point = await until(() => evaluate(`(() => {
      const button = ${query}
      if (!button) return null
      button.scrollIntoView({ block: 'nearest' })
      const { x, y, width, height } = button.getBoundingClientRect()
      const target = document.elementFromPoint(x + width / 2, y + height / 2)
      return button.contains(target) ? { x: x + width / 2, y: y + height / 2 } : null
    })()`), `Could not click ${query}`)
    await send('Input.dispatchMouseEvent', { type: 'mousePressed', button: 'left', clickCount: 1, ...point })
    await send('Input.dispatchMouseEvent', { type: 'mouseReleased', button: 'left', clickCount: 1, ...point })
  }
  const button = (scope, text) => `[...document.querySelectorAll(${JSON.stringify(scope)})]
    .find((node) => node.textContent.trim() === ${JSON.stringify(text)})`
  const select = (id) => `document.querySelector('[data-picker="${id}"]')`
  const read = (id) => evaluate(`${select(id)}?.textContent.trim()`)
  const option = (text) => button('.nc-item', text)

  await click(button('button', 'Create a bot'))
  await click(select('bot-app'))
  await click(option('Codex'))
  assert.equal(await read('bot-app'), 'Codex', 'Choosing Codex blanked the App instead of selecting it')
  assert.equal(await read('bot-model'), 'App default', 'No Model picker')
  await click(select('bot-model'))
  await click(option('Codex sample model'))
  assert.equal(await read('bot-model'), 'Codex sample model')
  await click(select('bot-app'))
  await click(option('Claude Code'))
  assert.equal(await read('bot-model'), 'App default', 'A model from the previous App carried over')
  await click(select('bot-model'))
  await click(option('Claude Code alternate model'))
  console.log('Bots smoke: App selection and Model picker passed')

  const schedule = '.bt-schedule:first-of-type'
  const memory = '.bt-schedule:last-of-type'
  const modes = () => evaluate(`[...document.querySelectorAll('.bt-schedules input:checked')].map(input => input.value)`)
  const openSchedules = () => click("document.querySelector('.bt-schedules > summary')")
  assert.equal(await evaluate("document.querySelector('.bt-schedule-status')?.textContent"), 'Both on Auto')
  await openSchedules()
  assert.deepEqual(await modes(), ['auto', 'auto'])
  assert.equal(await evaluate("!!document.querySelector('.bt-schedules input[type=text], .bt-schedules input[type=time]')"), false)
  await click(button(`${schedule} label`, 'Set time'))
  await click(button(`${schedule} button`, 'Weekdays'))
  await click(button(`${schedule} button`, 'Fri'))
  assert.equal(await evaluate(`document.querySelector('${schedule} input[type="time"]').value`), '09:00')
  await evaluate(`(() => {
    const input = document.querySelector('${schedule} input[type="time"]')
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(input, '14:30')
    input.dispatchEvent(new Event('input', { bubbles: true }))
  })()`)
  await click(button(`${schedule} button`, 'Use custom cron'))
  assert.equal(await evaluate(`document.querySelector('${schedule} input[type="text"]').value`), '30 14 * * 1,2,3,4')
  await click(button(`${schedule} button`, 'Use day and time'))

  await click("document.querySelector('.bt-editor-identity input')")
  await send('Input.insertText', { text: 'Smoke bot' })
  await click(button('.bt-modal button', 'Create bot'))
  await click(button('.bots-view button', 'Configure'))
  assert.equal(await read('bot-app'), 'Claude Code')
  assert.equal(await read('bot-model'), 'Claude Code alternate model')
  await openSchedules()
  assert.deepEqual(await modes(), ['fixed', 'auto'])
  assert.equal(await evaluate(`document.querySelector('${schedule} input[type="time"]').value`), '14:30')
  assert.equal(await evaluate(`[...document.querySelectorAll('${schedule} button[aria-pressed="true"]')]
    .map((day) => day.textContent.trim()).join(',')`), 'Mon,Tue,Wed,Thu')

  await click(button(`${memory} label`, 'Set time'))
  await click(button(`${memory} button`, 'Use custom cron'))
  await click(`document.querySelector('${memory} input[type="text"]')`)
  await evaluate(`document.querySelector('${memory} input[type="text"]').select()`)
  await send('Input.insertText', { text: '0 3 1 * *' })

  await send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'reduce' }] })
  await send('Emulation.setDeviceMetricsOverride', { width: 375, height: 844, deviceScaleFactor: 1, mobile: false })
  assert.ok(await evaluate(`(() => {
    const panel = document.querySelector('.bt-modal')
    const schedule = document.querySelector('${schedule}')
    return panel.getBoundingClientRect().right <= window.innerWidth && schedule.scrollWidth <= schedule.clientWidth
  })()`), 'Look-around schedule overflows the dialog at 375px')
  if (process.env.BOTS_SCREENSHOT) {
    await evaluate(`document.querySelector('${schedule}').scrollIntoView({ block: 'nearest' })`)
    const { data } = await send('Page.captureScreenshot', { format: 'png' })
    await writeFile(process.env.BOTS_SCREENSHOT, Buffer.from(data, 'base64'))
  }
  await send('Emulation.clearDeviceMetricsOverride')
  await click(button(`${schedule} label`, 'Off'))
  await click(button('.bt-modal button', 'Save changes'))
  await click(button('.bots-view button', 'Configure'))
  await openSchedules()
  assert.deepEqual(await modes(), ['off', 'fixed'], 'Saved schedules did not preserve Off and fixed modes')
  assert.equal(await evaluate(`document.querySelector('${memory} input[type="text"]').value`), '0 3 1 * *')
  console.log('Bots smoke: both schedules default to Auto, and fixed, custom, and Off round-trip')

  await click(button('.bt-modal button', 'Cancel'))
  await click(button('.bots-view button', 'Open chat'))
  await until(() => evaluate(`document.querySelector('[data-picker="model"]')?.textContent.includes('Claude Code alternate model')`),
    'Opening a chat from the bot did not carry its saved model')
  console.log('Bots smoke: bot chat uses its saved model')
} finally {
  ws?.close()
  browser.kill()
  await exited
  await rm(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 150 }).catch(() => {})
}
