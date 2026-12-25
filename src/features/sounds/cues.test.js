import assert from 'node:assert/strict'
import test from 'node:test'
import { readdirSync } from 'node:fs'
import { KINDS } from '../notify/kinds.js'
import {
  CUES, CUE_ALIASES, EVENT_CUES, cueForEvent, cueNames, resolveCueName,
} from './cues.js'

test('every cue the features ask for by name is there', () => {
  const asked = [
    'approval', 'question', 'finished', 'failed', 'limited', 'started', 'answered', 'dismissed', 'unmuted', 'message',
    'peek', 'open', 'close', 'blip', 'tick', 'chime', 'send', 'error', 'pop', 'work', 'finish',
    'companion-hover', 'companion-love', 'companion-poke', 'companion-annoyed', 'companion-dizzy', 'companion-wave', 'companion-greeting',
    'capture-start', 'capture-ready', 'capture-pasted', 'capture-copied', 'capture-shutter', 'context-attached',
    'assistant-heard', 'voice-dictate-start',
    'rma_request', 'rma_question', 'rma_finished', 'rma_failed',
  ]
  assert.deepEqual(asked.filter((name) => !resolveCueName(name)), [])
})

test('an alias points at a cue and never shadows one', () => {
  for (const [alias, name] of Object.entries(CUE_ALIASES)) {
    assert.ok(cueNames().includes(name), `${alias} -> ${name}`)
    assert.ok(!cueNames().includes(alias), alias)
  }
  assert.equal(resolveCueName('nothing-like-this'), null)
  assert.equal(resolveCueName('constructor'), null)
  assert.equal(resolveCueName(undefined), null)
})

test('each cue is named once', () => {
  assert.equal(new Set(cueNames()).size, CUES.length)
})

test('events map to cues, and a chat already on screen finishes quietly', () => {
  assert.equal(cueForEvent('session-start'), 'started')
  assert.equal(cueForEvent('approval'), 'approval')
  assert.equal(cueForEvent('question'), 'question')
  assert.equal(cueForEvent('limited'), 'limited')
  assert.equal(cueForEvent('allowed'), 'answered')
  assert.equal(cueForEvent('answered'), 'answered')
  assert.equal(cueForEvent('denied'), 'dismissed')
  assert.equal(cueForEvent('handed-back'), 'dismissed')
  assert.equal(cueForEvent('unmuted'), 'unmuted')
  assert.equal(cueForEvent('step'), null)
  for (const event of Object.keys(EVENT_CUES)) {
    const quiet = cueForEvent(event, { looking: true })
    if (event === 'finished' || event === 'failed') assert.equal(quiet, null, event)
    else assert.equal(quiet, cueForEvent(event), event)
  }
})

test('cues are synthesised: the feature ships no recording', () => {
  const audio = /\.(wav|mp3|ogg|oga|m4a|aac|flac|aiff|aif|caf)$/i
  assert.deepEqual(readdirSync(new URL('./', import.meta.url)).filter((f) => audio.test(f)), [])
  assert.deepEqual(readdirSync(new URL('../../../public/', import.meta.url), { recursive: true }).filter((f) => audio.test(f)), [])
})

test('a cue has a switch in Settings only when something plays it', () => {
  const played = new Set(KINDS.filter((kind) => kind.listed).map((kind) => kind.cue))
  played.add(EVENT_CUES.unmuted)
  // The island's own: moving, choosing, sending and uploading.
  for (const name of ['peek', 'open', 'close', 'blip', 'tick', 'chime', 'send']) played.add(name)
  assert.deepEqual(CUES.filter((cue) => cue.listed).map((cue) => cue.name).sort(), [...played].sort())
})
