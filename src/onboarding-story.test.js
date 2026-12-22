import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import {
  DONE_KEY, MAX_NAME, OFFERED_KEY, PRACTICE_ITEM, STEP_KEY,
  canShowPractice, cleanName, decideFirstRun, practiceReply,
} from './onboarding-story.js'

const decide = (stored) => decideFirstRun((key) => stored[key] ?? null)
const read = (file) => readFileSync(new URL(file, import.meta.url), 'utf8')

test('a new profile sees the first run; a used one is marked done silently', () => {
  assert.deepEqual(decide({}), { action: 'show' })
  assert.deepEqual(decide({ [DONE_KEY]: '1' }), { action: 'done' })
  assert.deepEqual(decide({ 'openremote-whats-new-seen': '0.6.0' }), { action: 'mark-done' })
  assert.deepEqual(decide({ 'openremote-check-updates': 'off' }), { action: 'mark-done' })
})

test('one left halfway is offered once more, at the step it stopped on', () => {
  assert.deepEqual(decide({ [STEP_KEY]: 'practice', 'openremote-whats-new-seen': '1' }), { action: 'resume', step: 'practice' })
  assert.deepEqual(decide({ [STEP_KEY]: 'practice', [OFFERED_KEY]: '1' }), { action: 'mark-done' })
  assert.deepEqual(decide({ [STEP_KEY]: 'nonsense' }), { action: 'show' })
})

test('a name is one trimmed line with a limit', () => {
  assert.equal(cleanName('  Ada \n Lovelace  '), 'Ada Lovelace')
  assert.equal([...cleanName('é'.repeat(100))].length, MAX_NAME)
  assert.equal(cleanName(null), '')
})

test('the practice request is refused while a real one waits, and answers both ways', () => {
  assert.equal(canShowPractice({ waiting: true }), false)
  assert.equal(canShowPractice({ waiting: false }), true)
  assert.equal(PRACTICE_ITEM.input.command, 'echo "Hello from RMA"')
  assert.equal(practiceReply('deny'), 'Good call. Nothing ran.')
  assert.equal(practiceReply('allow'), "That's it. In a real chat, the command runs now.")
})

test('the practice answer stays in the window, and leaving clears it', () => {
  const view = read('./PracticeStep.jsx')
  assert.doesNotMatch(view, /answerDecision|\bapi\b\.|\.call\(/)
  assert.match(view, /practice: true/)
  assert.match(view, /settle\(key\)/)
  assert.match(view, /<DecisionCard/)
})

test('the app decides from the same rule, and a finished first run lands on New chat', () => {
  const app = read('./App.jsx')
  assert.match(app, /decideFirstRun\(/)
  assert.match(app, /goView\('new'\)/)
})

test('the card\'s first button keeps its fill outside a chat, where the card is borrowed', () => {
  // --cv-attention is declared on .chatview only; the first run and the sample
  // chats draw the same card without it.
  assert.match(read('./chatview.css'), /\.cv-tool-actions button\.primary \{\s*background: var\(--cv-attention, var\(--attention\)\);/)
  assert.match(read('./onboarding.css'), /^\.ob-input \{/m)
})
