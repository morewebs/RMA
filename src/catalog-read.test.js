// A model catalog that failed to load used to read as "this App lists no
// models": the console's lookup turned every failure into an empty list, the
// composer hid its model picker, and nothing asked again until the App was
// switched. These tests pin the two halves of the fix: the read that asks
// again after a failure (unit tested here), and the wiring that keeps a
// failure a failure on its way to the views (read from their source, as the
// other wiring tests here do, since this repo has no test renderer).

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import { CATALOG_RETRY_MS, readCatalog } from './catalog-read.js'

// A clock the test drives: `schedule` queues, `tick` runs the next one.
// Spread into readCatalog's options, only `schedule` and `cancel` are taken.
function fakeClock() {
  const queue = []
  const waited = []
  return {
    waited,
    schedule: (fn, ms) => {
      waited.push(ms)
      const timer = { fn, cancelled: false }
      queue.push(timer)
      return timer
    },
    cancel: (timer) => {
      timer.cancelled = true
    },
    pending: () => queue.filter((t) => !t.cancelled).length,
    tick: async () => {
      const timer = queue.shift()
      if (timer && !timer.cancelled) timer.fn()
      await flush()
    },
  }
}
const flush = () => new Promise((resolve) => setImmediate(resolve))

test('a list that loads is handed over once, with nothing scheduled after', async () => {
  const clock = fakeClock()
  const lists = []
  readCatalog(async () => [{ model: 'a' }], { onList: (l) => lists.push(l), ...clock })
  await flush()
  assert.deepEqual(lists, [[{ model: 'a' }]])
  assert.equal(clock.pending(), 0)
})

test('an empty list is an answer, not a failure', async () => {
  const clock = fakeClock()
  const lists = []
  let fails = 0
  readCatalog(async () => [], { onList: (l) => lists.push(l), onFail: () => fails++, ...clock })
  await flush()
  assert.deepEqual(lists, [[]])
  assert.equal(fails, 0)
  assert.equal(clock.pending(), 0)
})

test('a failed read is reported and asked again until it loads', async () => {
  const clock = fakeClock()
  const answers = [new Error('503'), new Error('503'), [{ model: 'a' }]]
  let asks = 0
  const lists = []
  const fails = []
  readCatalog(
    async () => {
      const next = answers[asks++]
      if (next instanceof Error) throw next
      return next
    },
    { onList: (l) => lists.push(l), onFail: (error) => fails.push(error.message), ...clock },
  )
  await flush()
  assert.deepEqual(fails, ['503'])
  assert.deepEqual(lists, [])
  await clock.tick()
  await clock.tick()
  assert.equal(asks, 3)
  assert.deepEqual(fails, ['503', '503'])
  assert.deepEqual(lists, [[{ model: 'a' }]])
  assert.equal(clock.pending(), 0)
})

test('the waits grow, then hold at the last one', async () => {
  const clock = fakeClock()
  readCatalog(async () => { throw new Error('down') }, { onList: () => {}, ...clock })
  await flush() // the first failure schedules the first wait
  for (let i = 0; i < CATALOG_RETRY_MS.length + 1; i++) await clock.tick()
  const last = CATALOG_RETRY_MS.at(-1)
  assert.deepEqual(clock.waited, [...CATALOG_RETRY_MS, last, last])
  for (let i = 1; i < CATALOG_RETRY_MS.length; i++) {
    assert.ok(CATALOG_RETRY_MS[i] > CATALOG_RETRY_MS[i - 1], 'each wait is longer')
  }
})

test('stopping cancels the next ask and drops an answer still in flight', async () => {
  const clock = fakeClock()
  let fail = true
  let release
  const lists = []
  const stop = readCatalog(
    () => (fail ? Promise.reject(new Error('down')) : new Promise((r) => { release = r })),
    { onList: (l) => lists.push(l), ...clock },
  )
  await flush()
  fail = false
  await clock.tick() // the retry is now in flight
  stop()
  release([{ model: 'late' }])
  await flush()
  assert.deepEqual(lists, [], 'a view that moved on is not handed the old list')
  assert.equal(clock.pending(), 0)
})

const source = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')
const between = (text, from, to) => {
  const start = text.indexOf(from)
  const end = text.indexOf(to, start + from.length)
  assert.ok(start >= 0 && end > start, `${from} .. ${to} not found`)
  return text.slice(start, end)
}

test('the console lookup lets a failure through instead of answering []', () => {
  for (const [file, end] of [
    ['state/console.jsx', 'const refreshModels'],
    ['web/console.jsx', 'const endpointsFor'],
  ]) {
    const body = between(source(file), 'const modelsFor', end)
    assert.doesNotMatch(body, /catch\s*(\([^)]*\))?\s*\{\s*return \[\]/, `${file}: a failure is not an empty list`)
  }
})

test('New chat asks again after a failure and clears its note when the list lands', () => {
  const newchat = source('NewChat.jsx')
  assert.match(newchat, /own: \(\) => apiFor\(target\)\.appAccountModels\(currentHarness\.id, managedAccountId\),\s*existing: \(\) => modelsFor\(currentHarness\.id, target\),/)
  const effect = between(newchat, 'readCatalog(', 'return () => {')
  assert.match(effect, /setCarryNote\(\(note\) => \(note === MODELS_DID_NOT_LOAD \? null : note\)\)/)
  assert.match(effect, /onFail:/)
  assert.match(newchat, /stopModels\(\)/, 'the retry stops when the setup changes')
})

test('a new chat whose account was signed out says so instead of waiting for a list', () => {
  const newchat = source('NewChat.jsx')
  const failed = between(newchat, 'onFail: (error) => {', 'function onModelList')
  assert.match(failed, /managedAccountId && error\?\.status === 409/)
  assert.match(failed, /setAccountSelection\(\{ key: accountKey, id: managedAccountId \}\)/, 'no other sign-in takes its place')
  assert.match(failed, /accountState\.recheck\(\)\.then\(sayIt\)/)
  assert.match(newchat, /signedOut && carryNote === MODELS_DID_NOT_LOAD \? null/)
})

test('an open chat asks again after a failure, and its picker never waits forever', () => {
  const chat = source('ChatView.jsx')
  assert.match(chat, /own: \(\) => apiFor\(chatExecutor\)\.appAccountModels\(chat\.harness, chat\.appAccountId\),\s*existing: \(\) => modelsFor\(chat\.harness/)
  assert.match(chat, /stopModels\(\)/)
})

test('every model picker of an account asks for its own list and says when it is not', () => {
  for (const file of ['NewChat.jsx', 'ChatView.jsx', 'BotRun.jsx', 'AutomationForm.jsx']) {
    const view = source(file)
    const reads = view.match(/\baccountModels\(\{/g)?.length ?? 0
    assert.equal(reads, file === 'ChatView.jsx' ? 2 : 1, file)
    assert.equal(view.match(/\.appAccountModels\(/g)?.length, reads, `${file}: no list is read past the rule`)
    assert.match(view, /BORROWED_MODELS : null/, file)
  }
})

test('Settings keeps its model row when the lookup fails', () => {
  const settings = source('settings-pages/NewChatsStart.jsx')
  const body = between(settings, 'modelsFor(app.id)', 'return () => {')
  assert.match(body, /\.catch\(/, 'a rejected lookup is handled, not left unhandled')
})
