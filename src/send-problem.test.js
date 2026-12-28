import assert from 'node:assert/strict'
import test from 'node:test'
import { STILL_WORKING, UNREACHABLE, consoleError, errorCopy } from './error-copy.js'
import { canTryAgain, plainWords, sendProblem } from './send-problem.js'

const failed = (message, more = {}) => Object.assign(new Error(message), more)

test('a failed send says what became of the message, and names no part of RMA', () => {
  const lost = 'RMA did not answer, so this message may not have been sent.'
  assert.equal(sendProblem(new TypeError('Failed to fetch')), lost)
  assert.equal(sendProblem(failed('The daemon did not answer in time', { status: 0, code: 'timeout' })), lost)
  assert.equal(sendProblem(failed('the daemon is busy', { status: 409 })), 'Not sent. RMA is busy.')
  const gone = 'session 2d9b9fc0-30a2-4dd9-8fd5-e89c36ddbefd is not running'
  assert.equal(sendProblem(failed(gone, { status: 404 })), 'Not sent. The App in this chat is not running.')
  assert.equal(sendProblem(failed('HTTP 500', { status: 500 })), 'This message was not sent.')
  assert.equal(sendProblem(failed('', { code: STILL_WORKING })), 'RMA is still sending this message.')
  assert.equal(sendProblem(consoleError('Codex reads no pictures')), 'Codex reads no pictures.')
})

test('another try is offered only where it can end differently', () => {
  assert.equal(canTryAgain(new TypeError('Failed to fetch')), true)
  assert.equal(canTryAgain(failed('busy', { status: 409 })), true)
  assert.equal(canTryAgain(failed('', { code: STILL_WORKING })), true)
  assert.equal(canTryAgain(Object.assign(new Error('Choose an App account first.'), { again: true })), true)
  assert.equal(canTryAgain(consoleError('A picture is over 5 MB')), false)
  assert.equal(canTryAgain(new Error('There is no answer to copy yet.')), false)
})

test('every line of error-copy reads plainly in the message box', () => {
  for (const error of [
    failed('the chat is busy', { status: 409 }), failed('HTTP 500', { status: 500 }), failed('', { status: 0 }),
    failed('SSE HTTP 503'), failed('SSE HTTP 404'), failed('no such model'), consoleError('Pick a model'),
    failed('', { code: STILL_WORKING }), failed('', { code: 'timeout' }), 'thrown words', null,
  ]) {
    const line = plainWords(errorCopy(error))
    assert.doesNotMatch(line, /daemon|console|\u201c|\u201d|RMA could not reach RMA/i, line)
    assert.match(line, /[.!?]$/)
  }
  assert.equal(plainWords(`${UNREACHABLE} Check that it is running, then try again.`), 'RMA is not responding.')
  assert.equal(plainWords(errorCopy(failed('the chat is busy', { status: 409 }))), 'The chat is busy.')
})
