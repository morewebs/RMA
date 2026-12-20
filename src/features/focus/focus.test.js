import assert from 'node:assert/strict'
import test from 'node:test'
import { searchSettings, visibleSections } from '../../settings-search.js'
import { focusAvailable, focusCommands, watchFocus } from './focus-ipc.js'
import { canSurface, clock, label, remainingSeconds } from './focus.js'

const running = {
  phase: 'rest', paused: false, deadline: 30_000, remaining: 24,
  notice: 'rest', noticeUntil: 14_000,
}

test('Focus is searchable in desktop Settings only', () => {
  assert.equal(visibleSections(false).find(({ id }) => id === 'focus')?.group, 'integrations')
  assert.ok(!visibleSections(true).some(({ id }) => id === 'focus'))
  assert.ok(!visibleSections(false, { web: true }).some(({ id }) => id === 'focus'))
  const keys = searchSettings('focus timer').map(({ key }) => key)
  for (const key of ['focus-on', 'focus-work', 'focus-rest']) assert.ok(keys.includes(key), key)
})

test('the phase notice expires on the 8-second boundary without extending the deadline', () => {
  assert.equal(label(running, 6_000), 'Focus timer · Rest')
  assert.equal(label(running, 13_999), 'Focus timer · Rest')
  assert.equal(label(running, 14_000), '00:16')
  assert.equal(label({ ...running, notice: 'work' }, 6_000), 'Focus timer · Work')
  assert.equal(label({ phase: null }, 14_000), 'Focus timer')
})

test('clock never counts below zero and does not wrap after 99 minutes', () => {
  assert.equal(clock(5_999), '99:59')
  assert.equal(clock(6_000), '100:00')
  assert.equal(clock(0.05), '00:01')
  assert.equal(remainingSeconds(running, 30_100), 0)
  assert.equal(remainingSeconds({ ...running, paused: true, deadline: null }, 999_999), 24)
})

test('a landing only takes the host when no decision or other expanded view has priority', () => {
  assert.equal(canSurface({ expanded: false, view: 'other' }), true)
  for (const view of ['overview', 'empty', 'finished', 'error']) {
    assert.equal(canSurface({ expanded: true, view }), true, view)
  }
  assert.equal(canSurface({ expanded: true, view: 'chat' }), false)
  assert.equal(canSurface({ pendingApproval: true, expanded: false }), false)
  assert.equal(canSurface({ pendingQuestion: true, expanded: false }), false)
})


test('the web console never calls native Focus commands', async () => {
  assert.equal(focusAvailable, false)
  assert.equal(await focusCommands.start(), null)
  const dispose = watchFocus(() => assert.fail('web subscription received a native event'))
  dispose()
})
