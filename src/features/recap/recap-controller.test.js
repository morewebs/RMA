import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { createRecapController, startedWork } from './recap-controller.js'
import { createOpenRequest } from './open.js'

const MONDAY_9 = new Date(2026, 9, 5, 9, 0)
const LAST_MONDAY = new Date(2026, 8, 28).getTime() / 1000

function rig({ now = MONDAY_9, prefs = {}, turns = 6, quiet = () => true, marked = true } = {}) {
  const log = { history: [], marked: [], shown: [] }
  const history = {
    turns: Array.from({ length: turns }, (_, i) => ({ app: 'claude', project: 'rma', start: LAST_MONDAY + 3600 * (i + 1), end: LAST_MONDAY + 3600 * (i + 1) + 60 })),
    decisions: [],
    prefs: { enabled: true, hide_projects: false, last_shown_week: '', ...prefs },
  }
  const controller = createRecapController({
    client: {
      history: async (since) => { log.history.push(since); return history },
      markShown: async (week) => { log.marked.push(week); return { marked } },
    },
    now: () => now,
    isQuiet: quiet,
    show: (card) => log.shown.push(card),
  })
  return { controller, log }
}

// The delay runs on a mocked clock, so the check is left pending until ticked.
async function run(context, promise) {
  for (let i = 0; i < 5; i++) await Promise.resolve()
  context.mock.timers.tick(1500)
  return promise
}

test('Monday from 8 opens once, after 1.5 s, with last week', async (context) => {
  context.mock.timers.enable({ apis: ['setTimeout'] })
  const { controller, log } = rig()
  const first = controller.check()
  for (let i = 0; i < 5; i++) await Promise.resolve()
  context.mock.timers.tick(1499)
  assert.equal(log.shown.length, 0)
  assert.equal(await controller.check(), false, 'one check at a time')
  context.mock.timers.tick(1)
  assert.equal(await first, true)
  assert.deepEqual(log.history, [LAST_MONDAY])
  assert.deepEqual(log.marked, ['2026-10-05'])
  assert.equal(log.shown[0].summary.turnCount, 6)
  assert.equal(log.shown[0].week, '2026-10-05')
})

test('not before 8, not on another day, and the clock is asked first', async (context) => {
  context.mock.timers.enable({ apis: ['setTimeout'] })
  for (const now of [new Date(2026, 9, 5, 7, 30), new Date(2026, 9, 6, 9, 0)]) {
    const { controller, log } = rig({ now })
    assert.equal(await run(context, controller.check()), false)
    assert.deepEqual(log.history, [])
  }
})

test('a week already shown, an empty one or history off shows and marks nothing', async (context) => {
  context.mock.timers.enable({ apis: ['setTimeout'] })
  for (const options of [{ prefs: { last_shown_week: '2026-10-05' } }, { turns: 0 }, { prefs: { enabled: false } }]) {
    const { controller, log } = rig(options)
    assert.equal(await run(context, controller.check()), false)
    assert.deepEqual([log.marked, log.shown], [[], []], JSON.stringify(options))
  }
})

test('nothing interrupts: busy before, or a request arriving during the delay', async (context) => {
  context.mock.timers.enable({ apis: ['setTimeout'] })
  const busy = rig({ quiet: () => false })
  assert.equal(await run(context, busy.controller.check()), false)
  assert.deepEqual(busy.log.history, [])
  let calls = 0
  const late = rig({ quiet: () => ++calls === 1 })
  assert.equal(await run(context, late.controller.check()), false)
  assert.deepEqual([late.log.marked, late.log.shown], [[], []])
})

test('a week another window marked first is not shown again', async (context) => {
  context.mock.timers.enable({ apis: ['setTimeout'] })
  const { controller, log } = rig({ marked: false })
  assert.equal(await run(context, controller.check()), false)
  assert.equal(log.shown.length, 0)
})

test('asking for it opens any day, an empty week included, and marks nothing', async () => {
  const { controller, log } = rig({ now: new Date(2026, 9, 8, 15), turns: 0 })
  await controller.open()
  assert.equal(log.shown[0].summary, null)
  assert.equal(log.shown[0].asked, true)
  assert.deepEqual(log.marked, [])
})

test('an App starting work is a change into starting or working', () => {
  const seen = new Map()
  assert.equal(startedWork(seen, [{ id: 'a', status: 'working' }]), false, 'the first list is the picture')
  assert.equal(startedWork(seen, [{ id: 'a', status: 'working' }]), false)
  assert.equal(startedWork(seen, [{ id: 'a', status: 'idle' }]), false)
  assert.equal(startedWork(seen, [{ id: 'a', status: 'starting' }]), true)
  assert.equal(startedWork(seen, [{ id: 'a', status: 'working' }]), false)
  assert.equal(startedWork(seen, [{ id: 'a', status: 'working' }, { id: 'b', status: 'working' }]), true)
})

test('the first chat of a window that opened with none still counts', () => {
  const seen = new Map()
  assert.equal(startedWork(seen, []), false)
  assert.equal(startedWork(seen, [{ id: 'a', status: 'working' }]), true)
})

test('a card the person asked for does not depend on the notification switches', () => {
  const host = readFileSync(new URL('./RecapHost.jsx', import.meta.url), 'utf8')
  assert.match(host, /if \(asked\) return toastStore\.push\(/)
})

test('looking again keeps the week on screen, and its share dialog open', () => {
  const view = readFileSync(new URL('./WeekReview.jsx', import.meta.url), 'utf8')
  assert.match(view, /const current = result\?\.api === api \? result : null/)
  assert.match(view, /aria-busy=\{Boolean\(api\?\.ready && current\?\.request !== request\)\}/)
})

test('a request to see the week is taken once', () => {
  let opened = 0
  const request = createOpenRequest(() => opened++)
  const heard = []
  request.on(() => heard.push(request.take()))
  request.open()
  assert.equal(opened, 1)
  assert.deepEqual(heard, [true])
  assert.equal(request.take(), false)
})

test('the card waits for its moments, never a timer', () => {
  const read = (file) => readFileSync(new URL(file, import.meta.url), 'utf8')
  const host = read('./RecapHost.jsx')
  assert.match(host, /visibilitychange/)
  assert.match(host, /sessionsAnswered/)
  assert.match(host, /startedWork\(/)
  assert.match(host, /recap:\/\/open/)
  for (const file of ['./RecapHost.jsx', './recap-controller.js', './RecapCard.jsx']) assert.doesNotMatch(read(file), /setInterval|\u2014/, file)
  const card = read('./RecapCard.jsx')
  assert.match(card, /className="pv"|'pv'/)
  const css = read('./recap.css')
  assert.match(css, /\.wr-face \{[^}]*grid-area: 1 \/ 1/)
  assert.match(read('../../App.jsx'), /!isMobile && <RecapHost/)
})
