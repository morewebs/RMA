import assert from 'node:assert/strict'
import { test } from 'node:test'
import { FOLDED_STYLES, dominantUsed, foldedStyle, foldedText, foldedWidth, usageBand, compactWords } from './folded.js'

const now = new Date(2026, 11, 22, 14, 5)

test('an unknown stored style reads as the companion', () => {
  assert.equal(foldedStyle('weather'), 'companion')
  assert.equal(foldedStyle(undefined), 'companion')
  for (const style of FOLDED_STYLES) assert.equal(foldedStyle(style), style)
})

test('width is the words and padding, between 80 and 280', () => {
  assert.equal(foldedWidth(10), 80)
  assert.equal(foldedWidth(100), 132)
  assert.equal(foldedWidth(100, 12), 144)
  assert.equal(foldedWidth(100, 16), 148)
  assert.equal(foldedWidth(900), 280)
})

test('time and date follow the language', () => {
  assert.equal(foldedText('time', { now, locale: 'en-GB' }).text, '14:05')
  assert.match(foldedText('time', { now, locale: 'en-US' }).text, /^02:05\sPM$/)
  assert.match(foldedText('datetime', { now, locale: 'en-GB' }).text, /^Tue,? 22 Dec {2}14:05$/)
  assert.match(foldedText('datetime', { now, locale: 'en-US' }).text, /^Tue,? Dec 22 {2}02:05\sPM$/)
})

test('unknown usage and nothing playing both fall back to the time', () => {
  assert.equal(foldedText('usage', { now, locale: 'en-GB', usage: null }).text, '14:05')
  assert.equal(foldedText('playing', { now, locale: 'en-GB' }).text, '14:05')
  assert.deepEqual(foldedText('usage', { now, usage: { app: 'Claude Code', used: 73 } }),
    { text: 'Claude Code 27% left', dot: 'amber', note: false })
})

test('the dominant window is the more used one, and a window past its reset counts as unused', () => {
  const windows = [{ left: 40 }, { left: 70 }]
  assert.equal(dominantUsed(windows, 0), 60)
  assert.equal(dominantUsed([{ left: 40, reset: 5 }, { left: 70 }], 10), 30)
  assert.equal(dominantUsed([], 0), null)
})

test('bands change at 50 and 80 percent used', () => {
  assert.deepEqual([null, 49, 50, 79, 80].map(usageBand), ['unknown', 'green', 'amber', 'amber', 'red'])
})

test('the compact clock is always there when on, and words join it only when they must be read', () => {
  const clock = 'Tue 22'
  assert.deepEqual(compactWords({ connected: true, waiting: 0, working: 2 }, clock), { label: '', clock })
  assert.deepEqual(compactWords({ connected: true, waiting: 1, working: 0 }, clock), { label: '1 needs you', clock })
  assert.deepEqual(compactWords({ connected: false, waiting: 0, working: 0 }, clock), { label: 'Connecting', clock })
  assert.deepEqual(compactWords({ connected: true, waiting: 0, working: 2 }, null), { label: '2 working', clock: null })
})
