import assert from 'node:assert/strict'
import test from 'node:test'
import { failureSentence, limitFrom, liveFacts, promptStep, recordIsCurrent } from './live.js'

test('a prompt step is the words without their wrapping', () => {
  assert.equal(promptStep('<task-notification><summary>Tests passed</summary><x>1</x></task-notification>'), 'Tests passed')
  assert.equal(promptStep('<task-notification><x>1</x></task-notification>'), '')
  assert.equal(promptStep('<command-message>c</command-message><command-name>/compact</command-name>'), '/compact')
  assert.equal(promptStep('<system-reminder>secret\nrules</system-reminder>Fix <b>the</b>\n bug'), 'Fix the bug')
  assert.equal(promptStep('<local-command-stdout>out</local-command-stdout>go'), 'go')
  assert.equal(promptStep('a'.repeat(61)).length, 60)
  assert.equal(promptStep('  '), '')
})

test('a failure says the first thing the App said, else one sentence per type', () => {
  assert.equal(failureSentence({ error_message: 'Boom\n\nstack', message: 'other' }), 'Boom')
  assert.equal(failureSentence({ error_details: 'details', message: 'm' }), 'details')
  assert.equal(failureSentence({ message: 'm' }), 'm')
  assert.equal(failureSentence({ error: { message: 'nested' } }), 'nested')
  const types = ['rate_limit', 'overloaded', 'authentication_failed', 'oauth_org_not_allowed', 'billing_error',
    'server_error', 'max_output_tokens', 'model_not_found']
  for (const error_type of types) assert.notEqual(failureSentence({ error_type }), 'No detail available.', error_type)
  assert.equal(failureSentence({ error_type: 'other' }), 'No detail available.')
})

test('a usage limit is recognised, with its reset time when it carries one', () => {
  assert.deepEqual(limitFrom('Claude AI usage limit reached|1760000000'), { resetsAt: 1760000000000 })
  assert.deepEqual(limitFrom("Vous avez atteint la limite d'utilisation"), { resetsAt: null })
  assert.deepEqual(limitFrom('usage_limit_exceeded'), { resetsAt: null })
  assert.deepEqual(limitFrom('API Error: 429 slow down'), { resetsAt: null })
  assert.equal(limitFrom('The build failed on line 429'), null)
  const noon = new Date(2026, 0, 5, 12, 0).getTime()
  assert.equal(limitFrom('usage limit, resets 3pm', noon).resetsAt, new Date(2026, 0, 5, 15, 0).getTime())
  assert.equal(limitFrom('usage limit, resets at 9:30', noon).resetsAt, new Date(2026, 0, 6, 9, 30).getTime())
})

const prompt = { kind: 'message', role: 'user', text: 'run the tests' }
const running = { kind: 'tool', name: 'Bash', input: { command: 'npm test' }, result: null, state: 'ok' }
const done = { ...running, result: 'ok' }
const reply = { kind: 'message', role: 'agent', text: 'All **green**.\n\ndetail' }

test('a turn goes from thinking to working to finished', () => {
  assert.equal(liveFacts([prompt], 'working').activity, 'thinking')
  const busy = liveFacts([prompt, running], 'working')
  assert.equal(busy.activity, 'working')
  assert.equal(busy.running, true)
  assert.equal(busy.tool.name, 'Bash')
  assert.equal(liveFacts([prompt, done], 'working').running, false)
  const finished = liveFacts([prompt, done, reply], 'idle')
  assert.equal(finished.activity, 'finished')
  assert.equal(finished.lastLine, 'All green.')
  assert.deepEqual(finished.steps.map((step) => step.text), ['run the tests', 'Ran npm test', 'All green.'])
})

test('an interrupted turn marks nothing, a failed one says why', () => {
  const stopped = liveFacts([prompt, reply, { kind: 'message', turnEnd: 'interrupted' }], 'idle')
  assert.equal(stopped.activity, 'idle')
  assert.equal(stopped.lastLine, '')
  const failed = liveFacts([prompt, { kind: 'message', turnEnd: 'failed', reason: 'out of memory' }], 'idle')
  assert.equal(failed.activity, 'failed')
  assert.equal(failed.failure, 'out of memory')
  const limited = liveFacts([prompt, { kind: 'message', turnEnd: 'failed', reason: 'usage limit reached' }], 'idle')
  assert.equal(limited.activity, 'limited')
  assert.equal(liveFacts([prompt], 'failed', { error: 'process died' }).failure, 'process died')
  assert.equal(liveFacts([prompt], 'failed').failure, 'No detail available.')
})

test('a pending request is named by its kind, and a new prompt clears the past', () => {
  const ask = (decisionKind) => ({ kind: 'decision', pending: true, decisionKind })
  assert.equal(liveFacts([prompt, ask('question')], 'waiting').activity, 'question')
  assert.equal(liveFacts([prompt, ask('approval')], 'waiting').activity, 'approval')
  const again = liveFacts([prompt, reply, prompt], 'working')
  assert.equal(again.lastLine, '')
  assert.equal(again.tool, null)
})

test('the last 20 steps are kept and their numbers keep counting', () => {
  const items = [prompt, ...Array.from({ length: 30 }, () => done)]
  const { steps } = liveFacts(items, 'working')
  assert.equal(steps.length, 20)
  assert.equal(steps.at(-1).seq, 31)
})

test('a transcript behind the list is not current', () => {
  assert.equal(recordIsCurrent({ attention_head: 5 }, { timeline: [], foldedSeq: 3 }), false)
  assert.equal(recordIsCurrent({ attention_head: 5 }, { timeline: [], foldedSeq: 4 }), true)
  assert.equal(recordIsCurrent({ updated_at: 10 }, { timeline: [], foldedAt: 11 }), true)
  assert.equal(recordIsCurrent({}, undefined), false)
})
