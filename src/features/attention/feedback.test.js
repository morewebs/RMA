import assert from 'node:assert/strict'
import test from 'node:test'
import { questionResponse } from '../../chat-question.js'
import { answerCue } from './feedback.js'

test('an allow or an answer sounds as sent, a no sounds as dismissed', () => {
  for (const choice of ['allow', 'acceptForSession', 'once', 'Postgres', questionResponse([['a']]), { kind: 'answers' }, { kind: 'text' }]) {
    assert.equal(answerCue(choice), 'answered', String(choice))
  }
  for (const choice of ['deny', 'decline', 'reject', 'cancel', questionResponse(null), { kind: 'skip' }]) {
    assert.equal(answerCue(choice), 'dismissed', String(choice))
  }
  const acp = { options: [{ optionId: 'nope', kind: 'reject_once' }] }
  assert.equal(answerCue('nope', acp), 'dismissed')
})
