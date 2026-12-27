import assert from 'node:assert/strict'
import test from 'node:test'
import { limitDraft, limitProblem, limitRuleBody, limitRunWords, limitSteps, testLine } from './limit-rule.js'

const draft = (more) => ({ ...limitDraft(null, 'opencode'), url: 'http://localhost:3000/limit', ...more })

test('a new one waits 15 seconds and says continue', () => {
  assert.equal(limitProblem(draft()), null)
  assert.deepEqual(limitRuleBody(draft(), { name: ' ' }), {
    name: '', harness: 'opencode', method: 'POST', url: 'http://localhost:3000/limit', headers: [], wait_seconds: 15, text: 'continue',
  })
})

test('it names what is missing', () => {
  assert.equal(limitProblem(draft({ harness: null })), 'Choose an App.')
  assert.equal(limitProblem(draft({ url: ' ' })), 'Write the address of the request.')
  for (const url of ['localhost:3000', 'file:///c:/x', 'hello']) assert.match(limitProblem(draft({ url })), /must start with http/)
  for (const wait of ['', '-1', '3601', '1.5', 'x']) assert.match(limitProblem(draft({ wait })), /^Wait between/)
  for (const wait of ['0', '3600']) assert.equal(limitProblem(draft({ wait })), null)
  assert.match(limitProblem(draft({ headers: [{ name: '', value: 'x' }] })), /header a name/)
})

test('a saved header value is not known here, so it is left out and kept', () => {
  const saved = { id: 'r', harness: 'opencode', method: 'PUT', url: 'https://a.test', headers: ['Authorization'], wait_seconds: 0, text: 'go', workspace: '/w', body: '{}' }
  const form = limitDraft(saved)
  assert.deepEqual(form.headers, [{ name: 'Authorization', value: '', saved: true }])
  const body = limitRuleBody(form, { id: 'r', name: 'Mine' })
  assert.deepEqual(body.headers, [{ name: 'Authorization' }])
  assert.deepEqual([body.id, body.workspace, body.body, body.wait_seconds], ['r', '/w', '{}', 0])
  form.headers[0].value = 'new'
  form.headers.push({ name: ' ', value: '' })
  assert.deepEqual(limitRuleBody(form).headers, [{ name: 'Authorization', value: 'new' }])
})

test('a GET carries no body', () => {
  assert.equal('body' in limitRuleBody(draft({ method: 'GET', body: 'x' })), false)
})

test('its steps, its test and its runs are said in words', () => {
  const rule = { method: 'POST', url: 'http://localhost:3000/limit?key=secret', wait_seconds: 15, text: 'continue' }
  assert.equal(limitSteps(rule), 'POST to localhost:3000, wait 15 seconds, send “continue”')
  assert.match(limitSteps({ ...rule, wait_seconds: 0 }), /do not wait/)
  assert.match(limitSteps({ ...rule, wait_seconds: 300 }), /wait 5 minutes/)
  assert.match(testLine({ ok: true, status: 204 }), /would go on/)
  assert.match(testLine({ ok: false, status: 500 }), /500, so the chat would not go on/)
  assert.equal(testLine({ ok: false, error: 'No answer.' }), 'No answer.')
  assert.deepEqual(limitRunWords({ state: 'continued', status: 200 }), { state: 'Went on', detail: 'Answered 200' })
  assert.deepEqual(limitRunWords({ state: 'failed', status: 503, error: 'It answered 503.' }), { state: 'Did not go on', detail: 'It answered 503.' })
})
