import assert from 'node:assert/strict'
import test from 'node:test'
import { relayAppSignIn } from './app-signin.js'

test('a competing Codex sign-in does not stop or retry the existing attempt', async () => {
  const conflict = Object.assign(new Error('Codex sign-in is already running.'), { status: 409 })
  let starts = 0
  let stops = 0
  const relay = relayAppSignIn({
    startSignIn: async () => { starts += 1; throw conflict },
    stopSignIn: async () => { stops += 1 },
  }, 'codex', { method: 'browser_oauth', wait: async () => {} })
  await assert.rejects(relay.promise, error => error === conflict)
  assert.deepEqual([starts, stops], [1, 0])
})

test('closing a pending Codex sign-in stops only the run in its receipt', async () => {
  let acknowledge
  const calls = []
  const relay = relayAppSignIn({
    startSignIn: () => new Promise(resolve => { acknowledge = resolve }),
    stopSignIn: async (...args) => { calls.push(args) },
  }, 'codex', { method: 'browser_oauth' })
  relay.cancel()
  acknowledge({ result: { run_id: 'our-sign-in', running: true } })
  await relay.promise
  assert.deepEqual(calls, [['codex', { runId: 'our-sign-in' }]])
})

test('machine sign-in does not display a replacement run', async () => {
  const received = []
  const relay = relayAppSignIn({
    startSignIn: async () => ({ run_id: 'ours', running: true }),
    signInView: async () => ({ run_id: 'another', running: true }),
  }, 'codex', { wait: async () => {}, onBeat: view => received.push(view.run_id) })
  await assert.rejects(relay.promise, /no longer current/)
  assert.deepEqual(received, ['ours'])
})

test('the relay emits the receipt and later beats in order, even after a dropped read', async () => {
  const received = []
  const waits = []
  const first = { running: true, lines: [] }
  const challenge = { running: true, lines: ['https://example.com/device'] }
  const finished = { running: false, done: { ok: true } }
  let polls = 0
  const api = {
    startSignIn: async (id) => {
      assert.equal(id, 'grok')
      return { result: first }
    },
    signInView: async (_, signal) => {
      assert.equal(signal.aborted, false)
      if (++polls === 1) throw Error('temporary error')
      return polls === 2 ? challenge : finished
    },
  }
  const relay = relayAppSignIn(api, 'grok', {
    wait: async (ms) => waits.push(ms),
    onBeat: (beat) => received.push(beat),
    onSettled: async () => received.push('refreshed'),
  })
  assert.equal(await relay.promise, finished)
  assert.deepEqual(waits, [800, 800, 800])
  assert.deepEqual(received, [first, challenge, finished, 'refreshed'])
})

test('an in-flight read after cancellation never reaches the closed dialog', async () => {
  const received = []
  let resolvePoll
  let polling
  const started = new Promise((resolve) => { polling = resolve })
  const relay = relayAppSignIn({
    startSignIn: async () => ({ running: true }),
    signInView: async (_, signal) => {
      polling(signal)
      return new Promise((resolve) => { resolvePoll = resolve })
    },
  }, 'claude', { wait: async () => {}, onBeat: (beat) => received.push(beat) })
  const signal = await started
  relay.cancel()
  resolvePoll({ running: false, done: { ok: true } })
  assert.equal(signal.aborted, true)
  assert.equal(await relay.promise, undefined)
  assert.deepEqual(received, [{ running: true }])
})
