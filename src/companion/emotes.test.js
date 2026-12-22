import assert from 'node:assert/strict'
import test from 'node:test'
import { createEmoteHub, EVENT_EMOTES } from './emotes.js'
import { CompanionEngine } from './engine.js'
import { EMOTE_EYE } from './states.js'

test('every event names a real emote', () => {
  for (const row of Object.values(EVENT_EMOTES)) assert.ok(EMOTE_EYE[row.emote])
})

test('an event reaches every attached companion with its cue', () => {
  const got = []
  const hub = createEmoteHub({ cue: (name) => got.push(name) })
  const detach = hub.attach({ triggerEmote: (name, d) => got.push([name, d]) })
  assert.equal(hub.emote('look-chosen'), true)
  assert.equal(hub.emote('desktop-finished'), true)
  assert.equal(hub.emote('nonsense'), false)
  detach()
  hub.emote('muted')
  assert.deepEqual(got, ['pop', ['proud', undefined], ['happy', 1.2]])
})

test('channel messages are spaced 4 s apart', () => {
  let now = 0
  const hub = createEmoteHub({ clock: () => now })
  assert.equal(hub.emote('bot-message'), true)
  now = 3999
  assert.equal(hub.emote('bot-message'), false)
  now = 4000
  assert.equal(hub.emote('bot-message'), true)
})

test('events are forwarded only while the companion is away', () => {
  let out = false
  const sent = []
  const hub = createEmoteHub({ forward: (event) => sent.push(event), away: () => out })
  hub.emote('muted')
  out = true
  hub.emote('unmuted')
  assert.deepEqual(sent, ['unmuted'])
})

test('a finish celebrates once per change', () => {
  let t = 0
  const engine = new CompanionEngine({ clock: () => t, random: () => 0.5 })
  engine.setState('finished')
  engine.tweens.delete('roll')
  engine.setState('finished')
  assert.equal(engine.tweens.has('roll'), false)
  engine.setState('idle')
  engine.setState('finished')
  assert.equal(engine.tweens.has('roll'), true)
})
