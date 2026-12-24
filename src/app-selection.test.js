import test from 'node:test'
import assert from 'node:assert/strict'
import { appSwitchAvailability, carryAppDraft } from './app-selection.js'

test('the picker explains a blocked switch and what a successful switch will carry', () => {
  const ready = { reachable: true, supported: true, busy: false }
  assert.match(appSwitchAvailability({ ...ready, reachable: false }).note, /Reconnect/)
  assert.match(appSwitchAvailability({ ...ready, supported: false }).note, /Update RMA/)
  assert.equal(appSwitchAvailability({ ...ready, busy: true }).allowed, false)
  const working = appSwitchAvailability({ ...ready, working: true })
  assert.equal(working.allowed, true, 'a running reply never blocks the switch')
  assert.equal(working.stops, true, 'it is asked about first')
  assert.match(working.note, /stops this reply/)
  assert.equal(appSwitchAvailability(ready).stops, false)
  const queued = appSwitchAvailability({ ...ready, queued: true })
  assert.equal(queued.allowed, true)
  assert.match(queued.note, /next message/)
  assert.match(queued.note, /stay paused/)
})

test('carrying a draft keeps an existing unsent New chat draft and avoids duplicating the same text', () => {
  assert.equal(carryAppDraft('already waiting', 'next task'), 'already waiting\n\nnext task')
  assert.equal(carryAppDraft('next task', 'next task'), 'next task')
  assert.equal(carryAppDraft('', 'next task'), 'next task')
  assert.equal(carryAppDraft('already waiting', ''), 'already waiting')
})
