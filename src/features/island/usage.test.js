import assert from 'node:assert/strict'
import { test } from 'node:test'
import { appUsage, trayLines, usageCadence, usageWords } from './usage.js'
import { usageView } from '../../app-usage.js'
import { targetSize } from './geometry.js'

const row = (app, five, week, extra = {}) => ({ app, windows: [{ label: '5-hour limit', left: five }, { label: 'Weekly', left: week }], ...extra })

test('the most used window speaks for the App', () => {
  assert.deepEqual(appUsage([row('claude', 40, 70)], 'claude', 0), { app: 'claude', left: 40, band: 'amber' })
  // A window past its reset counts as unused.
  const reset = { app: 'claude', windows: [{ left: 1, reset: 5 }, { left: 80 }] }
  assert.equal(appUsage([reset], 'claude', 10).left, 80)
})

test('the bands change at 50 and 80 percent used', () => {
  const band = (used) => appUsage([row('claude', 100 - used, 100)], 'claude', 0).band
  assert.deepEqual([49, 50, 79, 80].map(band), ['green', 'amber', 'amber', 'red'])
})

test('limits nobody reported are unknown, and a named account is not the default', () => {
  assert.deepEqual(appUsage([row('codex', 9, 9, { id: 'work' })], 'codex', 0), { app: 'codex', left: null, band: 'unknown' })
  assert.equal(usageWords(null), 'Not known')
  assert.equal(usageWords(27), '27% left')
})

test('limits are read only while something shows them', () => {
  const prefs = { foldedStyle: 'companion', usageCompact: false, usageOpen: [] }
  const every = (over, state = 'folded', card = false) => usageCadence({ ...prefs, ...over }, state, card)
  assert.equal(every({}), 0)
  assert.equal(every({ foldedStyle: 'usage' }), 300)
  assert.equal(every({ foldedStyle: 'usage' }, 'compact'), 0)
  assert.equal(every({ usageCompact: true }, 'compact'), 60)
  assert.equal(every({ usageCompact: true }, 'folded'), 0)
  assert.equal(every({ usageOpen: ['codex'] }, 'open'), 60)
  assert.equal(every({}, 'open', true), 30)
})

test('the tray is kept true every five minutes, without slowing what is on screen', () => {
  const prefs = { foldedStyle: 'companion', usageCompact: true, usageOpen: [], usageTray: true }
  assert.equal(usageCadence(prefs, 'folded'), 300)
  assert.equal(usageCadence(prefs, 'compact'), 60)
  assert.equal(usageCadence({ ...prefs, position: 'top-left' }, 'compact'), 300)
})

test('the tray has a line for each App that says what it has left', () => {
  const windows = [{ label: '5-hour limit', left: 62 }, { label: 'Weekly limit', left: 80 }]
  assert.deepEqual(trayLines(usageView([
    { app: 'claude', windows }, { app: 'codex', windows: [] }, { app: 'codex', id: 'work', windows },
  ], null)), ['Claude Code: 5 hours 62% left, Week 80% left'])
})

test('an App with several model groups still has one short tray line', () => {
  const windows = [
    { label: 'Gemini Models Weekly', left: 99 }, { label: 'Gemini Models 5-hour limit', left: 100 },
    { label: 'Claude and GPT models Weekly', left: 12 }, { label: 'Claude and GPT models 5-hour limit', left: 40 },
  ]
  assert.deepEqual(trayLines(usageView([{ app: 'agy', windows }], null)), ['Antigravity: 5 hours 40% left, Week 12% left'])
})

test('the compact island grows by 64 only with both the clock and the gauge', () => {
  assert.equal(targetSize('compact', { clock: true }).w, 288)
  assert.equal(targetSize('compact', { gauge: true }).w, 288)
  assert.equal(targetSize('compact', { clock: true, gauge: true }).w, 352)
})

test('a corner island draws no folded line and no gauge, so it reads for neither', () => {
  const prefs = { foldedStyle: 'usage', usageCompact: true, usageOpen: ['codex'], position: 'bottom-right' }
  assert.equal(usageCadence(prefs, 'folded'), 0)
  assert.equal(usageCadence(prefs, 'compact'), 0)
  assert.equal(usageCadence(prefs, 'open'), 60)
  assert.equal(usageCadence({ ...prefs, position: 'top' }, 'folded'), 300)
})
