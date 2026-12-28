import assert from 'node:assert/strict'
import test from 'node:test'
import { offeredSuggestion, suggestionKey } from './prompt-suggestion.js'
import { chatFromSession, foldEvent, mergeSessionIntoChat } from './state/reducer.js'

const suggestion = { id: 7, text: 'run the tests' }
const open = { suggestion, text: '', app: { prompt_suggestions: true } }

test('a guess is offered only in an empty box of a resting chat', () => {
  assert.equal(offeredSuggestion(open), suggestion)
  assert.equal(offeredSuggestion({ ...open, app: null }), suggestion, 'an older daemon says nothing of a switch')
  for (const no of [{ suggestion: null }, { text: 'a' }, { attachments: 1 }, { queued: 1 }, { busy: true }, { writable: false },
    { dismissed: 7 }, { app: { prompt_suggestions: false } }]) {
    assert.equal(offeredSuggestion({ ...open, ...no }), null, JSON.stringify(no))
  }
  assert.equal(offeredSuggestion({ ...open, dismissed: 3 }), suggestion, 'the next guess is offered again')
})

test('Tab takes the guess, Escape puts it away, and every other key is left alone', () => {
  assert.equal(suggestionKey({ key: 'Tab' }), 'use')
  assert.equal(suggestionKey({ key: 'Escape' }), 'dismiss')
  assert.equal(suggestionKey({ key: 'Tab', shiftKey: true }), null)
  assert.equal(suggestionKey({ key: 'Tab', isComposing: true }), null)
  assert.equal(suggestionKey({ key: 'Enter' }), null)
})

test('a guess waits through polls and ends when the next turn starts', () => {
  const session = { id: 's', harness: 'claude', status: 'idle', updated_at: 5 }
  const chat = chatFromSession(session)
  foldEvent(chat, { seq: 7, at: 9, type: 'prompt.suggested', turn: 1, text: 'run the tests' })
  assert.deepEqual(chat.suggestion, suggestion)
  assert.equal(chat.timeline.length, 0, 'nobody said it')
  // The daemon leaves the chat's stamp alone for a guess, so a poll taken
  // after it carries an older one and must still count.
  const polled = mergeSessionIntoChat(chat, { ...session, title: 'Named', status: 'stopped' })
  assert.deepEqual(polled.suggestion, suggestion)
  assert.equal(polled.status, 'stopped')
  foldEvent(polled, { seq: 8, at: 10, type: 'turn.started', turn: 2 })
  assert.equal(polled.suggestion, null)
})

test('a guess of the App a chat left does not follow it', () => {
  const chat = chatFromSession({ id: 's', harness: 'claude', status: 'idle', updated_at: 5 })
  foldEvent(chat, { seq: 7, at: 6, type: 'prompt.suggested', turn: 1, text: 'run the tests' })
  foldEvent(chat, { seq: 8, at: 7, type: 'session.updated', session: { id: 's', harness: 'codex', status: 'idle', updated_at: 7 } })
  assert.equal(chat.suggestion, null)
})
