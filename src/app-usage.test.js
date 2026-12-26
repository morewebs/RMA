import test from 'node:test'
import assert from 'node:assert/strict'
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
  assert.deepEqual(work.windows, [{ label: '5-hour limit', left: 93 }, { label: 'Weekly limit', left: 42 }])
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
