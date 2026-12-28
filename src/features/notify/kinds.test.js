import assert from 'node:assert/strict'
import test from 'node:test'
import { cueByName } from '../sounds/cues.js'
import { KINDS, cueFor, kindById } from './kinds.js'

test('every kind a track names exists', () => {
  for (const id of ['approval', 'question', 'app_access', 'finished', 'failed', 'limited', 'bot_done', 'service', 'update', 'whats-new', 'focus', 'recap']) {
    assert.ok(kindById(id), id)
  }
})

test('only what waits for an answer is a request', () => {
  assert.deepEqual(KINDS.filter((k) => k.request).map((k) => k.id), ['approval', 'question', 'app_access'])
})

test('cues are real cues', () => {
  for (const kind of KINDS) {
    const cue = cueFor(kind.id, {})
    if (cue) assert.ok(cueByName(cue), `${kind.id}: ${cue}`)
  }
})

test('a Bot run sounds like a finish, a service by its tone, and a payload may choose', () => {
  assert.equal(cueFor('bot_done'), 'finished')
  assert.equal(cueFor('service', { tone: 'failure' }), 'failed')
  assert.equal(cueFor('service', { tone: 'review' }), 'question')
  assert.equal(cueFor('service', { tone: 'success' }), 'finished')
  assert.equal(cueFor('service', { cue: 'tick' }), 'tick')
  assert.equal(cueFor('whats-new'), null)
})
