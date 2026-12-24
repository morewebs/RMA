import assert from 'node:assert/strict'
import test from 'node:test'
import {
  addressProblem,
  checkOutcome,
  failedStep,
  followCheck,
  freeName,
  stepAnnouncement,
  stepRows,
  suggestedName,
} from './connect-flow.js'

const draft = { kind: 'server', name: 'LiteLLM', models: [{ id: 'm', name: 'm', type: 'chat', tested: true }] }
const steps = (...states) => ['reach', 'key', 'models', 'reply', 'tools'].map((id, i) => ({ id, state: states[i] ?? 'pending' }))

test('there are always five rows in the same order', () => {
  assert.deepEqual(stepRows().map((row) => row.id), ['reach', 'key', 'models', 'reply', 'tools'])
  const partial = stepRows({ steps: [{ id: 'key', state: 'running' }, { id: 'reach', state: 'ok' }] })
  assert.deepEqual(partial.map((row) => row.state), ['ok', 'running', 'pending', 'pending', 'pending'])
  assert.equal(partial[0].label, 'Server reached')
  assert.equal(partial[1].label, 'Checking the key…')
  // A state from a newer daemon is not shown as a pass.
  assert.equal(stepRows({ steps: [{ id: 'reach', state: 'odd' }] })[0].state, 'pending')
})

test('a skipped step says whether it was unreached or not needed', () => {
  const failed = stepRows({ steps: steps('ok', 'failed', 'skipped', 'skipped', 'skipped'), done: true })
  assert.equal(failed[4].note, 'Not checked')
  const voice = stepRows({ steps: steps('ok', 'ok', 'ok', 'skipped', 'skipped'), done: true })
  assert.equal(voice[4].note, 'Not needed')
})

test('the outcome is announced once and names what failed', () => {
  assert.equal(stepAnnouncement(null), '')
  assert.equal(stepAnnouncement({ steps: steps('running') }), 'Reaching the server…')
  assert.equal(stepAnnouncement({ steps: steps('ok', 'failed'), done: true }), 'Key refused')
  assert.equal(stepAnnouncement({ steps: steps('ok', 'ok', 'ok', 'ok', 'ok'), done: true }), 'All checks passed')
  assert.equal(failedStep({ steps: steps('ok') }), null)
})

test('a pass can be connected and a failure can be kept', () => {
  assert.equal(checkOutcome({ steps: steps('ok') }), null)
  assert.deepEqual(checkOutcome({ steps: steps('ok', 'ok', 'ok', 'ok', 'ok'), done: true, draft }), { ok: true, failure: null, save: 'connect', useAnyway: false })
  const key = checkOutcome({ steps: steps('ok', 'failed'), done: true, draft: { ...draft, models: [] } }, { name: 'My server' })
  assert.equal(key.failure.title, 'My server refused the key.')
  assert.equal(key.save, 'later')
  assert.equal(key.useAnyway, false)
  const tools = checkOutcome({ steps: steps('ok', 'ok', 'ok', 'ok', 'failed'), done: true, draft })
  assert.equal(tools.useAnyway, true)
  assert.equal(tools.failure.action, 'model')
})

test('a finished check with no result is not a pass', () => {
  const outcome = checkOutcome({ steps: steps('ok', 'ok', 'ok', 'ok', 'ok'), done: true, draft: null })
  assert.equal(outcome.ok, false)
  assert.equal(outcome.save, null)
})

test('any form of an address is let through, because the machine cleans it', () => {
  for (const good of [
    '', 'localhost:4000', 'http://box/v1', 'https://api.example.com', '192.168.1.9:8080', '[::1]:4000',
    ' "http://localhost:4000/" ', 'http://localhost:4000//v1//', 'http://localhost:4000/v1/v1',
    'http:/localhost:4000/v1', 'HTTP://LOCALHOST:4000/V1/', 'http://localhost:4000/v1/chat/completions',
    'http://localhost:4000/v1/messages/', 'http://localhost:4000/v1/models?x=1#y', 'https://host/api/paas/v4',
    'https://host/v1/models?owner=a@b',
  ]) {
    assert.equal(addressProblem(good), null, good)
  }
})

test('a credential in the address or another protocol is refused', () => {
  assert.match(addressProblem('ftp://box'), /http/)
  assert.match(addressProblem('https://me:secret@box'), /Key field/)
  assert.match(addressProblem('me:secret@box:4000/v1'), /Key field/)
})

test('a new server is named by itself, or by where it is', () => {
  assert.equal(suggestedName(draft, 'localhost:4000'), 'LiteLLM')
  assert.equal(suggestedName({}, 'http://localhost:4000/v1'), 'localhost:4000')
  assert.equal(suggestedName({}, ' "http:/LOCALHOST:4000//v1" '), 'localhost:4000')
  assert.equal(suggestedName({}, ''), 'My server')
})

test('following a check rides out a dropped poll and stops on a refusal', async () => {
  const wait = async () => {}
  const answers = [new Error('dropped'), { steps: steps('running') }, { steps: steps('ok'), done: true }]
  const seen = []
  const last = await followCheck(async () => {
    const next = answers.shift()
    if (next instanceof Error) throw next
    return next
  }, (beat) => seen.push(beat), { wait })
  assert.equal(last.done, true)
  assert.equal(seen.length, 2)
  let reads = 0
  await assert.rejects(followCheck(async () => {
    reads += 1
    throw Object.assign(new Error('gone'), { status: 404 })
  }, () => {}, { wait }))
  assert.equal(reads, 1)
})

test('a check nobody is watching stops reporting', async () => {
  const controller = new AbortController()
  const seen = []
  const result = await followCheck(async () => {
    controller.abort()
    return { steps: [], done: true }
  }, (beat) => seen.push(beat), { signal: controller.signal, wait: async () => {} })
  assert.equal(result, null)
  assert.deepEqual(seen, [])
})

test('a second server gets a free name, because nobody is asked for one', () => {
  assert.equal(freeName('Ollama', []), 'Ollama')
  assert.equal(freeName('Ollama', [{ name: 'ollama' }]), 'Ollama 2')
  assert.equal(freeName('Ollama', [{ name: 'Ollama' }, { name: 'Ollama 2' }]), 'Ollama 3')
  assert.equal(freeName('Ollama', null), 'Ollama')
})
