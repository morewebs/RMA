import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import * as usage from './app-usage.js'

test('manager matches the App and account id, never falling back to another sign-in', () => {
  const rows = [
    { app: 'claude', id: null, windows: [{ label: 'Weekly', left: 23 }] },
    { app: 'codex', id: null, windows: [{ label: 'Weekly', left: 70 }] },
    { app: 'codex', id: 'work', credits: 0, windows: [
      { label: '5-hour limit', left: 93 }, { label: 'Weekly', left: 42 },
    ] },
  ]
  const accounts = usage.usageView(rows).accounts
  const work = usage.accountUsage(accounts, 'codex', 'work')
  assert.equal(work.credits, 0)
  assert.deepEqual(work.windows.map((w) => [w.name, w.left]), [['5 hours', 93], ['Week', 42]])
  assert.equal(usage.accountUsage(accounts, 'codex').windows[0].left, 70)
  assert.equal(usage.accountUsage(accounts, 'codex', 'other'), undefined)
  assert.equal(usage.accountUsage(accounts, 'claude', 'work'), undefined)
})

test('a missing weekly figure stays explicitly unavailable without changing the ring', () => {
  const view = usage.usageView([{ app: 'claude', windows: [
    { label: '5-hour limit', left: 83 }, { label: 'Weekly', left: 4, reset: 1000 },
  ] }], { harness: 'claude' }, 1001)
  assert.equal(view.accounts[0].weeklyMissing, true)
  assert.deepEqual(view.ring, { fiveHour: 83, weekly: null })
})

test('antigravity five-hour and weekly limits light up the ring and flag missing weekly', () => {
  const full = usage.usageView([{ app: 'agy', windows: [
    { label: '5-hour limit', left: 95 }, { label: 'Weekly', left: 98 },
  ] }], { harness: 'agy' }, 1000)
  assert.equal(full.accounts[0].weeklyMissing, false)
  assert.deepEqual(full.ring, { fiveHour: 95, weekly: 98 })

  const missingWeekly = usage.usageView([{ app: 'agy', windows: [
    { label: '5-hour limit', left: 95 },
  ] }], { harness: 'agy' }, 1000)
  assert.equal(missingWeekly.accounts[0].weeklyMissing, true)
  assert.deepEqual(missingWeekly.ring, { fiveHour: 95, weekly: null })
})

test('the upper and lower arcs show only the active account’s five-hour and weekly limits', () => {
  const rows = [
    { app: 'codex', windows: [{ label: 'Weekly', left: 2 }] },
    { app: 'codex', id: 'work', windows: [
      { label: '5-hour limit', left: 0, reset: 999 }, { label: 'Weekly', left: 59 },
      { label: 'Weekly Sonnet', left: 1 }, { label: '5-hour limit', left: 74 },
    ] },
  ]
  const view = usage.usageView(rows, { harness: 'codex', appAccountId: 'work' }, 1000)
  assert.equal(view.accounts[0].id, 'work')
  assert.deepEqual(view.ring, { fiveHour: 74, weekly: 59 })
  assert.deepEqual(usage.usageView(rows, { harness: 'codex' }, 1000).ring, { fiveHour: null, weekly: 2 })
  assert.deepEqual(usage.usageView(rows, {}, 1000).ring, { fiveHour: null, weekly: null })
})

const TWO_GROUPS = [
  { label: 'Gemini Models Weekly', group: 'Gemini Models', period: 'weekly', left: 99 },
  { label: 'Gemini Models 5-hour limit', group: 'Gemini Models', period: '5h', left: 100 },
  { label: 'Claude and GPT models Weekly', group: 'Claude and GPT models', period: 'weekly', left: 12 },
  { label: 'Claude and GPT models 5-hour limit', group: 'Claude and GPT models', period: '5h', left: 40 },
]
const labelsOnly = (windows) => windows.map(({ label, left }) => ({ label, left }))

test('model groups keep their own limits, shortest first, also from a daemon that sends labels alone', () => {
  for (const windows of [TWO_GROUPS, labelsOnly(TWO_GROUPS)]) {
    const [account] = usage.usageView([{ app: 'agy', windows }]).accounts
    assert.deepEqual(account.groups.map((g) => [g.name, g.windows.map((w) => [w.name, w.left])]), [
      ['Gemini models', [['5 hours', 100], ['Week', 99]]],
      ['Claude and GPT models', [['5 hours', 40], ['Week', 12]]],
    ])
    assert.equal(account.weeklyMissing, false, 'it reports two weekly limits')
    assert.equal(account.tightest.left, 12)
  }
})

test('the ring shows the group of the chat’s model, or the lowest, and says which', () => {
  const ring = (model, windows = TWO_GROUPS) => usage.usageView([{ app: 'agy', windows }], { harness: 'agy', model })
  const gemini = ring('gemini-3-pro')
  assert.deepEqual(gemini.ring, { fiveHour: 100, weekly: 99 })
  assert.equal(gemini.ringLabel, 'App usage for Gemini models: 5 hours 100% left, week 99% left')
  assert.deepEqual(ring('gpt-oss-120b').ring, { fiveHour: 40, weekly: 12 })
  for (const unknown of [null, 'some-model']) {
    assert.deepEqual(ring(unknown).ring, { fiveHour: 40, weekly: 12 })
    assert.equal(ring(unknown).ringLabel, 'App usage for Claude and GPT models (the lowest): 5 hours 40% left, week 12% left')
  }
  const mixed = TWO_GROUPS.map((w) => (w.left === 40 ? { ...w, left: 100 } : w.left === 100 ? { ...w, left: 30 } : w))
  assert.equal(ring(null, mixed).ringLabel,
    'App usage (the lowest): 5 hours 30% left (Gemini models), week 12% left (Claude and GPT models)')
})

test('a limit for every model speaks for a chat, and one for its own model joins it', () => {
  const windows = [{ label: '5-hour limit', left: 63 }, { label: 'Weekly', left: 41 }, { label: 'Weekly Opus', left: 7 }]
  const ring = (model) => usage.usageView([{ app: 'claude', windows }], { harness: 'claude', model })
  assert.equal(ring('sonnet').ringLabel, 'App usage: 5 hours 63% left, week 41% left')
  assert.equal(ring('claude-opus-4-6').ringLabel, 'App usage: 5 hours 63% left, week 7% left (Opus)')
  assert.deepEqual(ring(null).accounts[0].groups.map((g) => g.name), [null, 'Opus'])
})

test('a limit no rule knows keeps the words of its provider', () => {
  const names = (windows) => usage.usageView([{ app: 'grok', windows }]).accounts[0].windows.map((w) => w.name)
  assert.deepEqual(names([{ label: 'Plan limit', left: 5 }]), ['Plan limit'])
  assert.deepEqual(names([{ label: 'Other Models Burst', group: 'Other Models', period: null, left: 5 }]), ['Burst'])
  assert.deepEqual(names([{ label: '3-hour limit', left: 5 }, { label: 'Daily', left: 5 }, { label: 'Monthly', left: 5 }]), ['3 hours', 'Day', 'Month'])
})

test('of two limits that are equally low, the longer one is the one to know about', () => {
  const [account] = usage.usageView([{ app: 'codex', windows: [{ label: 'Weekly', left: 0 }, { label: '5-hour limit', left: 0 }] }]).accounts
  assert.equal(account.tightest.name, 'Week')
})

test('the wait for a reset stays short enough for its column', () => {
  const at = (minutes) => usage.resetWait(minutes * 60_000, 0)
  assert.deepEqual([0, 28, 60, 130, 661, 1440, 9600].map(at), ['1m', '28m', '1h', '2h 10m', '11h', '1d', '6d 16h'])
})

test('one account that could not be checked does not age the others', () => {
  assert.equal(usage.readAt([{ checked_at: 5, status: 'stale' }, { checked_at: 90 }, { checked_at: 80 }]), 80)
  assert.equal(usage.readAt([{ checked_at: 5, status: 'offline' }, { checked_at: 3, status: 'offline' }]), 3)
  assert.equal(usage.readAt([{}]), null)
  assert.equal(usage.troubleNote({ status: 'stale', checked_at: 0 }, 48 * 60_000), 'Couldn’t check, 48 min old')
  assert.equal(usage.troubleNote({ checked_at: 0 }, 1), null)
})

test('missing data never looks like a full or exhausted plan', () => {
  const rows = [{ app: 'grok', windows: [{ label: 'Weekly', left: null }] }, { app: 'claude', windows: [{ label: 'Weekly', left: 0 }] }]
  assert.equal(usage.usageView(rows, { harness: 'grok' }).ring.weekly, null)
  assert.equal(usage.usageView(rows, { harness: 'claude' }).ring.weekly, 0)
})

test('an outage keeps the limits and says how old they are', () => {
  const now = 10_000_000
  const row = { app: 'claude', status: 'offline', checked_at: now - 12 * 60_000, windows: [{ label: 'Weekly', left: 18 }] }
  const [account] = usage.usageView([row], null, now).accounts
  assert.equal(account.windows[0].left, 18)
  assert.equal(usage.usageTrouble(account, now), 'Couldn’t connect. These are from 12 min ago.')
  assert.equal(usage.usageTrouble({ status: 'offline' }, now), 'Couldn’t connect. RMA will try again.')
  assert.equal(usage.usageTrouble({ checked_at: now }, now), null)
})

test('a check that never came back takes nothing off the screen', () => {
  assert.deepEqual(usage.unreachedRows([{ app: 'codex', windows: [1] }]), [{ app: 'codex', windows: [1], status: 'unreached' }])
  for (const nothing of [null, false, []]) assert.equal(usage.unreachedRows(nothing), false)
})

test('an outage is asked about sooner than limits that are fine', () => {
  assert.equal(usage.usageDelay([{ status: 'offline' }], false), 20_000)
  assert.equal(usage.usageDelay(false, true), 20_000)
  assert.equal(usage.usageDelay([{}], true), 60_000)
  assert.equal(usage.usageDelay([{ status: 'rate_limited' }], false), 300_000)
})

test('the age of the limits is said in plain words, and never as the future', () => {
  const now = 10 * 24 * 3_600_000
  const ago = (ms) => usage.checkedWords(now - ms, now)
  assert.deepEqual([ago(-5000), ago(59_000), ago(60_000), ago(3 * 3_600_000), ago(72 * 3_600_000)],
    ['just now', 'just now', '1 min ago', '3 h ago', '3 days ago'])
  assert.equal(usage.checkedWords(undefined, now), null)
})

test('every App whose limits the machine reads shows them in Settings > Apps', () => {
  assert.deepEqual(usage.USAGE_APPS, ['codex', 'claude', 'grok', 'agy', 'muse'])
  const manager = readFileSync(new URL('./HarnessManagerModal.jsx', import.meta.url), 'utf8')
  assert.match(manager, /const showUsage = USAGE_APPS\.includes\(row\.id\)/)
})
