import assert from 'node:assert/strict'
import test from 'node:test'
import { LATER_MS, showsUpdateHint, updateInputs, updateWaiting } from './update-hint.js'

const base = { allowed: true, latest: '1.2.0', now: 1_000_000_000 }

test('waiting needs permission, a version, and a calm updater', () => {
  assert.equal(updateWaiting(base), true)
  for (const change of [{ allowed: false }, { latest: null }, { busy: true }, { failed: true }]) {
    assert.equal(updateWaiting({ ...base, ...change }), false)
  }
})

test('Later holds for 24 h, for that version only, and never from the future', () => {
  const later = (version, at) => updateWaiting({ ...base, later: { version, at } })
  assert.equal(later('1.2.0', base.now - LATER_MS + 1), false)
  assert.equal(later('1.2.0', base.now - LATER_MS), true)
  assert.equal(later('1.1.0', base.now), true)
  assert.equal(later('1.2.0', base.now + 1), true)
})

test('shown only idle or asleep, with no approval and no quiet', () => {
  assert.equal(showsUpdateHint({ ...base, state: 'idle' }), true)
  assert.equal(showsUpdateHint({ ...base, state: 'asleep' }), true)
  assert.equal(showsUpdateHint({ ...base, state: 'running' }), false)
  assert.equal(showsUpdateHint({ ...base, state: 'idle', approvalPending: true }), false)
  assert.equal(showsUpdateHint({ ...base, state: 'idle', quiet: true }), false)
})

test('the updater state reads into those inputs', () => {
  const found = { consent: true, enabled: true, available: { version: '2.0.0' }, checking: false, error: null }
  assert.deepEqual(updateInputs(found), { allowed: true, latest: '2.0.0', busy: false, failed: false, later: null })
  // Later on the update card quietens the tint for the same day.
  const later = { version: '2.0.0', at: 5 }
  assert.deepEqual(updateInputs({ ...found, later }).later, later)
  assert.equal(showsUpdateHint({ ...updateInputs({ ...found, later }), state: 'idle', now: 6 }), false)
  // With automatic looking off or unanswered, a version found by hand tints nothing.
  for (const consent of [false, null]) assert.equal(updateInputs({ ...found, consent }).allowed, false)
})
