import assert from 'node:assert/strict'
import test from 'node:test'

import { MAX_PANES, newLayout, leaves, paneCount, splitLeaf } from './split.js'
import {
  RACE_MAX,
  RACE_MIN,
  freePanes,
  lateCreate,
  offerableHarnesses,
  putAwayLateChat,
  raceLayout,
  racePlan,
  racePrompts,
  raceSummary,
  racePlace,
  racersFor,
  retryable,
  runRace,
  startRacer,
} from './race.js'

// What the daemon's capabilities list looks like, trimmed to the fields the
// rule reads: installed (`available`) and turned on (`enabled`).
const installed = (id, extra = {}) => ({ id, available: true, enabled: true, ...extra })

const OFFERED = [installed('claude'), installed('codex'), installed('grok'), installed('pi')]

test('the race offers the harnesses installed here, and only those', () => {
  const harnesses = [
    installed('claude'),
    installed('codex', { available: false }),
    installed('grok', { available: true, enabled: false }),
    installed('pi'),
  ]
  assert.deepEqual(
    offerableHarnesses(harnesses).map((h) => h.id),
    ['claude', 'pi'],
    'not installed, or turned off, is not on offer',
  )
  assert.deepEqual(offerableHarnesses(undefined), [])
})

test('two is the fewest that compares anything', () => {
  assert.equal(RACE_MIN, 2)
  assert.equal(RACE_MAX, MAX_PANES, 'the pane cap is the race cap')
  const plan = racePlan({ offerable: OFFERED, chosen: ['claude'], free: 4, prompt: 'x' })
  assert.equal(plan.canStart, false)
  assert.equal(plan.refusal.code, 'too-few')
})

test('a window with no free pane refuses before anything starts', () => {
  const plan = racePlan({ offerable: OFFERED, chosen: ['claude', 'codex'], free: 0, prompt: 'x' })
  assert.equal(plan.canStart, false)
  assert.equal(plan.refusal.code, 'no-panes')
  const one = racePlan({ offerable: OFFERED, chosen: ['claude', 'codex'], free: 1, prompt: 'x' })
  assert.equal(one.canStart, false, 'one pane cannot hold two chats')
  assert.equal(one.refusal.code, 'no-panes')
})

test('a race that does not fit names the harnesses that would be left out', () => {
  const plan = racePlan({
    offerable: OFFERED,
    chosen: ['claude', 'codex', 'grok'],
    free: 2,
    prompt: 'x',
  })
  assert.equal(plan.canStart, false)
  assert.equal(plan.refusal.code, 'not-enough-panes')
  assert.equal(plan.refusal.free, 2)
  assert.equal(plan.refusal.missing.length, 1, 'one harness does not fit, and it is named')
  assert.ok(plan.refusal.missing[0].length > 0)
})

test('four is the most a window shows, and an empty prompt starts nothing', () => {
  const four = racePlan({
    offerable: OFFERED,
    chosen: ['claude', 'codex', 'grok', 'pi'],
    free: 4,
    prompt: 'compare',
  })
  assert.equal(four.canStart, true, 'four is allowed at four free panes')
  assert.equal(four.count, 4)
  const empty = racePlan({ offerable: OFFERED, chosen: ['claude', 'codex'], free: 4, prompt: '  ' })
  assert.equal(empty.canStart, false)
  assert.equal(empty.refusal.code, 'no-prompt')
  const five = racePlan({
    offerable: [...OFFERED, installed('agy')],
    chosen: ['claude', 'codex', 'grok', 'pi', 'agy'],
    free: 4,
    prompt: 'x',
  })
  assert.equal(five.canStart, false)
  assert.equal(five.refusal.code, 'too-many')
})

test('a machine with nothing installed refuses in its own words', () => {
  const plan = racePlan({ offerable: [installed('claude', { available: false })], chosen: [], free: 4, prompt: 'x' })
  assert.equal(plan.canStart, false)
  assert.equal(plan.refusal.code, 'no-harnesses')
})

test('a harness the person did not pick, or one not on offer, is not in the plan', () => {
  const plan = racePlan({
    offerable: OFFERED,
    chosen: ['claude', 'claude', 'codex', 'agy'],
    free: 4,
    prompt: 'x',
  })
  assert.deepEqual(plan.chosen, ['claude', 'claude', 'codex'], 'unknown ids drop out')
  assert.equal(plan.count, 3)
})

test('the same prompt goes to every harness, trimmed once', () => {
  const calls = racePrompts(['claude', 'codex'], '  Which sorting is right?  ')
  assert.deepEqual(calls, [
    { harness: 'claude', text: 'Which sorting is right?' },
    { harness: 'codex', text: 'Which sorting is right?' },
  ])
  assert.deepEqual(racePrompts([], 'x'), [])
})

// A window whose focused pane is a chat of its own, so the race opens a new
// pane per chat instead of taking the primary.
const started = () => splitLeaf(newLayout(), 'p1', 'row', 'older-chat')

test('an empty primary pane takes the first chat, and the rest open beside it', () => {
  const race = raceLayout(newLayout(), ['a', 'b'])
  assert.equal(race.primary, 'a', 'the caller navigates the primary to the first chat')
  assert.equal(paneCount(race.layout), 2, 'one pane filled, one opened: no blank pane')
  assert.deepEqual(
    leaves(race.layout.root).map((leaf) => leaf.view),
    [null, 'b'],
    'the primary keeps its navigation view, so the order on screen is a then b',
  )
})

test('two to four chats fill the window, in the order they were chosen', () => {
  for (const count of [2, 3, 4]) {
    const views = Array.from({ length: count }, (_, i) => `chat-${i + 1}`)
    const race = raceLayout(newLayout(), views)
    assert.equal(race.primary, views[0], 'the primary pane takes the first chat')
    assert.equal(paneCount(race.layout), count, `${count} chats, ${count} panes`)
    assert.deepEqual(
      leaves(race.layout.root).map((leaf) => leaf.view),
      [null, ...views.slice(1)],
      'reading order is the order they were picked',
    )
  }
})

test('every race pane is the same width', () => {
  for (const count of [2, 3, 4]) {
    const views = Array.from({ length: count }, (_, i) => `chat-${i + 1}`)
    const layout = raceLayout(newLayout(), views).layout
    for (const size of layout.root.sizes) {
      assert.ok(Math.abs(size - 1 / count) < 0.001, `${count} chats share the window evenly`)
    }
  }
})

test('a race beside a chat you already had opens its own panes and evens the row', () => {
  // The focused pane is a chat, so it is not taken over: every race chat gets a
  // pane of its own, and the row they land in is evened out at one size, the
  // panes that were already in it included.
  const race = raceLayout(started(), ['a', 'b'])
  assert.equal(race.primary, null, 'a focused chat pane is not taken over')
  assert.equal(paneCount(race.layout), 4, 'the two chats already there, plus two')
  assert.deepEqual(
    leaves(race.layout.root).map((leaf) => leaf.view).slice(-2),
    ['a', 'b'],
    'the race chats read in the order they were picked',
  )
  for (const size of race.layout.root.sizes) {
    assert.ok(Math.abs(size - 0.25) < 0.001, 'four panes, one size each')
  }
})

test('free panes are what the cap leaves, counting a pane the race can fill', () => {
  assert.equal(freePanes(newLayout()), MAX_PANES, 'the primary is a pane a race can fill')
  assert.equal(freePanes(started()), MAX_PANES - 2, 'two panes, both in use')
  const full = raceLayout(started(), ['a', 'b']).layout
  assert.equal(paneCount(full), MAX_PANES)
  assert.equal(freePanes(full), 0)
  const refused = raceLayout(full, ['d', 'e'])
  assert.equal(refused.layout, full, 'past the cap the layout is handed back untouched')
  assert.equal(refused.primary, null)
})

test('an App retried on its own joins the race\'s row, at the same size', () => {
  const race = raceLayout(newLayout(), ['a', 'b', 'c'])
  const joined = raceLayout(race.layout, ['d'])
  assert.equal(joined.primary, null, 'the primary already shows the first chat')
  assert.deepEqual(leaves(joined.layout.root).map((leaf) => leaf.view), [null, 'b', 'c', 'd'], 'it reads last, beside the others')
  for (const size of joined.layout.root.sizes) {
    assert.ok(Math.abs(size - 0.25) < 0.001, 'four answers, one size')
  }
})

// ---- starting the Apps together ----

// A daemon double for the two steps of one App's start. `boot` decides what
// each App's create does (a chat id, or an error to throw), `send` what its
// prompt does; every call is recorded with the request id it carried.
const NAMES = { claude: 'Claude Code', codex: 'Codex', pi: 'Pi', grok: 'Grok' }
function daemon({ boot = {}, send = {} } = {}) {
  const calls = []
  const step = async (table, key, fallback) => {
    const outcome = table[key]
    const value = typeof outcome === 'function' ? await outcome() : outcome
    if (value instanceof Error) throw value
    return value ?? fallback
  }
  return {
    calls,
    deps: {
      create: async (harness, requestId) => {
        calls.push({ step: 'create', harness, requestId })
        return step(boot, harness, `chat-${harness}`)
      },
      prompt: async (id, text, requestId) => {
        calls.push({ step: 'prompt', id, text, requestId })
        return step(send, id, null)
      },
      describe: (err) => err.message,
      nameOf: (harness) => NAMES[harness] ?? harness,
    },
  }
}
const timeout = (requestId) => Object.assign(new Error('The daemon did not answer in time'), { status: 0, code: 'timeout', requestId })
const refusal = (message) => Object.assign(new Error(message), { status: 409 })

test('every App starts at once, and one slow boot holds up no other', async () => {
  let release = null
  const slow = new Promise((resolve) => {
    release = resolve
  })
  const { calls, deps } = daemon({ boot: { claude: () => slow } })
  const run = runRace(racersFor(['claude', 'codex', 'pi']), 'compare', deps)
  await new Promise((resolve) => setImmediate(resolve))
  assert.deepEqual(
    calls.filter((c) => c.step === 'create').map((c) => c.harness),
    ['claude', 'codex', 'pi'],
    'all three creates are out before the first one answers',
  )
  assert.deepEqual(
    calls.filter((c) => c.step === 'prompt').map((c) => c.id),
    ['chat-codex', 'chat-pi'],
    'the fast ones already have their prompt',
  )
  release('chat-claude')
  const done = await run
  assert.deepEqual(done.map((r) => r.state), ['started', 'started', 'started'])
  assert.deepEqual(done.map((r) => r.id), ['chat-claude', 'chat-codex', 'chat-pi'], 'in the order they were picked')
})

test('one App failing stops none of the others, and each outcome is its own', async () => {
  const { deps } = daemon({ boot: { pi: refusal('pi is not signed in') } })
  const done = await runRace(racersFor(['claude', 'codex', 'pi']), 'compare', deps)
  assert.deepEqual(done.map((r) => r.state), ['started', 'started', 'failed'])
  assert.equal(done[2].message, 'pi is not signed in')
  assert.equal(done[2].id, null, 'no chat was made for it')
  assert.equal(done[2].createRequest, null, 'a refusal is an answer: a retry is a new request')
})

test('a race left with one App after a partial failure offers that App a retry, not Start', async () => {
  // The audit's case: claude and codex start, pi does not. What is left is a
  // race of one, which racePlan refuses, so Start is off; the retry of pi on
  // its own row is what remains, and the sentence must not point at Start.
  const { deps } = daemon({ boot: { pi: refusal('pi took too long to start') } })
  const done = await runRace(racersFor(['claude', 'codex', 'pi']), 'compare', deps)
  const left = done.filter((r) => r.id == null).map((r) => r.harness)
  assert.equal(racePlan({ offerable: OFFERED, chosen: left, free: 2, prompt: 'x' }).refusal.code, 'too-few')
  const summary = raceSummary(done, { free: 2, nameOf: (h) => NAMES[h] })
  assert.doesNotMatch(summary.text, /Press Start/)
  assert.match(summary.text, /2 of 3 started/)
  assert.match(summary.text, /behind this dialog/, 'the chats that opened are said to be there')
  assert.equal(retryable(done[2], { free: 2 }), true, 'pi can be retried on its own, into the race')
  assert.deepEqual(summary.failures, [{ harness: 'pi', name: 'Pi', reason: 'pi took too long to start' }])
})

test('a retry of a create that timed out sends the same request id', async () => {
  const lost = timeout('req-pi-1')
  const first = daemon({ boot: { pi: lost } })
  const [pi] = await runRace(racersFor(['pi']), 'compare', first.deps)
  assert.equal(pi.state, 'failed')
  assert.equal(pi.createRequest, 'req-pi-1', 'the outcome is unknown, so the id is kept')
  const second = daemon({ boot: { pi: 'chat-pi' } })
  const again = await startRacer(pi, 'compare', second.deps)
  assert.equal(again.state, 'started')
  assert.equal(second.calls[0].requestId, 'req-pi-1', 'the daemon answers it from its receipt instead of starting a second chat')
  assert.equal(again.createRequest, null)
})

test('a chat whose prompt did not send is retried with the prompt alone', async () => {
  const first = daemon({ send: { 'chat-pi': timeout('req-prompt-1') } })
  const [pi] = await runRace(racersFor(['pi']), 'compare', first.deps)
  assert.equal(pi.state, 'failed')
  assert.equal(pi.id, 'chat-pi', 'the chat exists, so it has a pane')
  assert.equal(pi.promptRequest, 'req-prompt-1')
  assert.equal(retryable(pi, { free: 0 }), true, 'it needs no new pane to try again')
  const second = daemon()
  const again = await startRacer(pi, 'compare', second.deps)
  assert.equal(again.state, 'started')
  assert.deepEqual(
    second.calls.map((c) => [c.step, c.requestId]),
    [['prompt', 'req-prompt-1']],
    'no second chat, and the same prompt request',
  )
})

test('an App still booting when the race is called off is stopped, and gets no prompt', async () => {
  let release = null
  const booting = new Promise((resolve) => {
    release = resolve
  })
  let cancelled = false
  const discarded = []
  const { calls, deps } = daemon({ boot: { claude: () => booting } })
  const run = runRace(racersFor(['claude', 'codex']), 'compare', {
    ...deps,
    cancelled: () => cancelled,
    discard: async (id) => {
      discarded.push(id)
    },
  })
  await new Promise((resolve) => setImmediate(resolve))
  cancelled = true
  release('chat-claude')
  const done = await run
  assert.deepEqual(done.map((r) => r.state), ['cancelled', 'started'], 'what already started stays started')
  assert.deepEqual(discarded, ['chat-claude'])
  assert.equal(calls.some((c) => c.step === 'prompt' && c.id === 'chat-claude'), false, 'the called-off chat never hears the prompt')
})

test('each step is reported as it happens, so a row can say where its App is', async () => {
  const steps = []
  const { deps } = daemon()
  await runRace(racersFor(['claude']), 'compare', { ...deps, onRacer: (r) => steps.push(r.state) })
  assert.deepEqual(steps, ['creating', 'sending', 'started'])
})

test('a retry that needs a new pane waits for one', () => {
  const [pi] = racersFor(['pi'])
  const failed = { ...pi, state: 'failed', message: 'x' }
  assert.equal(retryable(failed, { free: 0 }), false, 'no pane for a new chat')
  assert.equal(retryable(failed, { free: 1 }), true)
  assert.equal(retryable({ ...failed, state: 'started' }, { free: 4 }), false, 'only a failure is retried')
  const summary = raceSummary(
    [{ ...pi, harness: 'claude', state: 'started', id: 'a' }, failed],
    { free: 0, nameOf: (h) => NAMES[h] },
  )
  assert.match(summary.text, /Close a pane to retry/)
})

test('a race where nothing started says so, and a race in progress says it can be cancelled', () => {
  const none = raceSummary(
    racersFor(['claude', 'codex']).map((r) => ({ ...r, state: 'failed', message: 'no' })),
    { free: 4, nameOf: (h) => NAMES[h] },
  )
  assert.match(none.text, /None of the 2 started/)
  assert.doesNotMatch(none.text, /behind this dialog/)
  const going = raceSummary(
    racersFor(['claude', 'codex']).map((r, i) => ({ ...r, state: i ? 'creating' : 'started' })),
    { free: 4, nameOf: (h) => NAMES[h] },
  )
  assert.equal(going.busy, true)
  assert.match(going.text, /Cancel/)
})

test('the race starts in the folder of the chat in focus, on the machine that chat runs on', () => {
  assert.deepEqual(racePlace(null, 'me'), { workspace: null, machine: null })
  assert.deepEqual(racePlace({ workspace: '/w', executor: null }, 'me'), { workspace: '/w', machine: null })
  assert.deepEqual(racePlace({ workspace: '/w', executor: 'me' }, 'me'), { workspace: '/w', machine: null })
  assert.deepEqual(racePlace({ workspace: '/w', executor: 'build-box' }, 'me'), { workspace: '/w', machine: 'build-box' })
  assert.deepEqual(racePlace({ executor: 'build-box' }, 'me'), { workspace: null, machine: 'build-box' })
})

test('a create whose answer never came back is asked after when the race is left', () => {
  const [claude] = racersFor(['claude'])
  assert.equal(lateCreate({ ...claude, state: 'failed', createRequest: 'req-1' }), 'req-1')
  assert.equal(lateCreate({ ...claude, state: 'failed', createRequest: null }), null, 'a refusal brought no chat')
  assert.equal(lateCreate({ ...claude, state: 'failed', id: 'chat-1', promptRequest: 'req-2' }), null, 'a chat that is up has its pane')
  assert.equal(lateCreate({ ...claude, state: 'started', id: 'chat-1' }), null)
})

test('a chat that came up after the race was left is put away, and nothing else is', async () => {
  const discarded = []
  const asked = []
  const answers = {
    up: [{ status: 'accepted' }, { status: 'completed', result: { id: 'chat-up' } }],
    never: [{ status: 'unknown' }],
    refused: [{ status: 'failed', error: 'no' }],
    stuck: [{ status: 'accepted' }, { status: 'accepted' }, { status: 'accepted' }, { status: 'completed', result: { id: 'chat-late' } }],
  }
  const deps = {
    receipt: async (id) => {
      asked.push(id)
      return answers[id].shift()
    },
    discard: async (id) => discarded.push(id),
    sleep: async () => {},
  }
  await Promise.all(['up', 'never', 'refused', 'stuck'].map((id) => putAwayLateChat(id, deps)))
  assert.deepEqual(discarded, ['chat-up'], 'only the chat that came up, which never had the prompt')
  assert.equal(asked.filter((id) => id === 'stuck').length, 3, 'asked on a short budget, not for good')
  await putAwayLateChat('gone', { ...deps, receipt: async () => { throw new Error('not answering') } })
  assert.deepEqual(discarded, ['chat-up'], 'a receipt that cannot be read ends the ask')
})
