import assert from 'node:assert/strict'
import test from 'node:test'
import { accountRoom, firstWithRoom, laterLabel, limitClock, limitLine, roomWords } from './chat-limit.js'

const NOW = new Date(2026, 0, 5, 12, 0).getTime()
const at = (day, hour) => new Date(2026, 0, day, hour, 0).getTime()

test('the line says when the limit resets, or that nobody knows', () => {
  assert.equal(limitLine({ reset: at(5, 15) }, 'Codex', NOW), `Codex’s limit is reached. It resets at ${limitClock(at(5, 15), NOW)}.`)
  assert.match(limitLine({ reset: at(7, 15) }, 'Codex', NOW), /It resets on /)
  assert.equal(limitLine({}, 'Codex', NOW), 'Codex’s limit is reached. It did not say when it resets.')
  assert.equal(limitLine({ reset: at(5, 9) }, 'Codex', NOW), 'Codex’s limit has reset.')
  assert.equal(limitLine(null, 'Codex', NOW), '')
})

test('a planned message is said before the reset, and near ones without a clock', () => {
  assert.match(limitLine({ reset: at(5, 15), next: { at: at(5, 15) } }, 'Codex', NOW), /This chat goes on at /)
  assert.equal(limitLine({ next: { at: NOW + 15_000 } }, 'Codex', NOW), 'Codex’s limit is reached. This chat goes on in a moment.')
})

test('waiting for the reset is offered once, and only when the time is known', () => {
  assert.match(laterLabel({ reset: at(5, 15) }, NOW), /^Continue at /)
  assert.equal(laterLabel({ reset: at(5, 9) }, NOW), 'Continue')
  assert.equal(laterLabel({}, NOW), null)
  assert.equal(laterLabel({ reset: at(5, 15), next: { at: at(5, 15) } }, NOW), null)
})

test('the App used last that has room is offered first', () => {
  const apps = [{ id: 'full', full: true, used: true }, { id: 'new', used: false }, { id: 'used', used: true }]
  assert.equal(firstWithRoom(apps).id, 'used')
  assert.equal(firstWithRoom(apps.slice(0, 2)).id, 'new')
  assert.equal(firstWithRoom(apps.slice(0, 1)), null)
  assert.equal(firstWithRoom(undefined), null)
})

test('a row of the limits is told by its tightest limit for every model', () => {
  const windows = [{ left: 60, group: null, reset: null }, { left: 12, group: null, reset: null }, { left: 1, group: 'Opus', reset: null }]
  assert.equal(accountRoom({ windows }, NOW), '12% left')
  assert.equal(accountRoom({ windows: windows.slice(2) }, NOW), null)
  assert.equal(accountRoom({ windows: [{ left: 0, group: null, reset: null }] }, NOW), 'Full')
  assert.equal(accountRoom(undefined, NOW), null)
})

test('an App says what is left of it, and nothing when that is not known', () => {
  assert.equal(roomWords({ left: 12 }, NOW), '12% left')
  assert.equal(roomWords({ left: null }, NOW), null)
  assert.equal(roomWords({ full: true, reset: null }, NOW), 'Full')
  assert.match(roomWords({ full: true, reset: at(5, 15) }, NOW), /^Full, resets at /)
})
