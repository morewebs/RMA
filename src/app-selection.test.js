import test from 'node:test'
import assert from 'node:assert/strict'
import { appSwitchAvailability, carryAppDraft } from './app-selection.js'

test('the picker explains a blocked switch and what a successful switch will carry', () => {
  const ready = { reachable: true, supported: true, busy: false }
  assert.match(appSwitchAvailability({ ...ready, reachable: false }).note, /Reconnect/)
  assert.match(appSwitchAvailability({ ...ready, supported: false }).note, /Update RMA/)
  assert.equal(appSwitchAvailability({ ...ready, busy: true }).allowed, false)
  const working = { ...ready, working: true }
  assert.equal(appSwitchAvailability({ ...working, keeps: true }).allowed, true, 'a running reply never blocks the pick')
  assert.match(appSwitchAvailability({ ...working, keeps: true }).note, /This reply finishes first/)
  assert.equal(appSwitchAvailability(working).allowed, false)
  assert.match(appSwitchAvailability(working).note, /Update RMA/, 'an older computer cannot hold the pick')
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
