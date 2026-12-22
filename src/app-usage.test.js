import test from 'node:test'
import { readFileSync } from 'node:fs'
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
    { label: '5-hour limit', left: 83 },
  ] }], { harness: 'claude' }, 1001)
  assert.equal(view.accounts[0].weeklyMissing, true)
  assert.deepEqual(view.ring, { fiveHour: 83, weekly: null })
})

test('a window whose reset has passed reads as unused, not as missing', () => {
  const view = usage.usageView([{ app: 'claude', windows: [
    { label: '5-hour limit', left: 83 }, { label: 'Weekly', left: 4, reset: 1000 },
  ] }], { harness: 'claude' }, 1001)
  assert.equal(view.accounts[0].weeklyMissing, false)
  assert.deepEqual(view.accounts[0].windows[1], { label: 'Weekly limit', left: 100, reset: 1000, resetReady: true })
  assert.deepEqual(view.ring, { fiveHour: 83, weekly: 100 })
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
  // The first 5-hour window has started over, so it reads as unused.
  assert.deepEqual(view.ring, { fiveHour: 100, weekly: 59 })
  assert.deepEqual(usage.usageView(rows, { harness: 'codex' }, 1000).ring, { fiveHour: null, weekly: 2 })
  assert.deepEqual(usage.usageView(rows, {}, 1000).ring, { fiveHour: null, weekly: null })
})

test('missing data never looks like a full or exhausted plan', () => {
  const rows = [{ app: 'grok', windows: [{ label: 'Weekly', left: null }] }, { app: 'claude', windows: [{ label: 'Weekly', left: 0 }] }]
  assert.equal(usage.usageView(rows, { harness: 'grok' }).ring.weekly, null)
  assert.equal(usage.usageView(rows, { harness: 'claude' }).ring.weekly, 0)
})

test('the panel shows freshness and resets only from what the daemon sent', () => {
  const source = readFileSync(new URL('./UsageDetails.jsx', import.meta.url), 'utf8')
  assert.match(source, /ageLabel\(account\.updated_at, now\)/)
  assert.match(source, /account\.resets !== undefined/)
  assert.doesNotMatch(source, /probe=codex/)
})
