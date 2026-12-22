import assert from 'node:assert/strict'
import test from 'node:test'
import { offeredOptions, optionRole } from './roles.js'

const roles = (ids, request) => ids.map((id) => optionRole({ id }, request))

test("each driver's own words get the right role", () => {
  assert.deepEqual(roles(['allow', 'deny']), ['allow', 'deny'])
  assert.deepEqual(roles(['accept', 'acceptForSession', 'decline', 'cancel']), ['allow', 'always', 'deny', 'other'])
  assert.deepEqual(roles(['once', 'always', 'reject']), ['allow', 'always', 'deny'])
  const acp = { options: [{ optionId: 'x', kind: 'allow_always' }, { optionId: 'y', kind: 'reject_always' }, { optionId: 'z', kind: 'allow_once' }] }
  assert.deepEqual(roles(['x', 'y', 'z'], acp), ['always', 'other', 'allow'])
  assert.deepEqual(roles(['true', 'false'], { type: 'extension_ui_request' }), ['allow', 'deny'])
  assert.deepEqual(roles(['true', 'unknown']), ['other', 'other'])
})

test('a secret asked about from another device can only be refused', () => {
  const options = [{ id: 'accept' }, { id: 'acceptForSession' }, { id: 'decline' }, { id: 'cancel' }]
  const ids = (facts) => offeredOptions(options, facts).map((o) => o.id)
  assert.deepEqual(ids({ secret: '.env', away: true }), ['decline', 'cancel'])
  assert.equal(ids({ secret: '.env', away: false }).length, 4)
  assert.equal(ids({ secret: null, away: true }).length, 4)
})
