import assert from 'node:assert/strict'
import test from 'node:test'
import { POLL_MS, POLL_TRIES, paymentUrlAllowed, planButton, waitForEntitlement } from './plans.js'

const plan = (id, available = true) => ({ id, available })

test('each plan has the button its state asks for', () => {
  assert.equal(planButton(plan('pro', false), { current: 'pro' }), 'soon')
  assert.equal(planButton(plan('free'), { current: 'free' }), 'current')
  assert.equal(planButton(plan('free'), { current: 'pro', billing: true }), 'manage')
  assert.equal(planButton(plan('free'), { current: 'pro', billing: true, comp: true }), null)
  assert.equal(planButton(plan('free'), { current: 'pro' }), null)
  assert.equal(planButton(plan('pro'), { current: 'pro', billing: true }), 'manage')
  assert.equal(planButton(plan('pro'), { current: 'pro' }), 'current')
  assert.equal(planButton(plan('pro'), { current: 'pro', billing: true, comp: true }), 'current')
  assert.equal(planButton(plan('pro'), { current: 'free' }), 'choose')
})

test('only the payment hosts over https are opened', () => {
  assert.equal(paymentUrlAllowed('https://checkout.stripe.com/c/1'), true)
  for (const bad of ['http://checkout.stripe.com/', 'https://checkout.stripe.com.example.test/', 'https://a@checkout.stripe.com/', 'https://checkout.stripe.com:444/', 'nonsense']) {
    assert.equal(paymentUrlAllowed(bad), false, bad)
  }
})

async function drive(entitled) {
  const due = []
  let result = null
  const stop = waitForEntitlement({ entitled, done: (yes) => { result = yes }, setTimer: (fn, ms) => { due.push({ fn, ms }); return due.length }, clearTimer: () => {} })
  let asked = 0
  while (asked < due.length && result === null) {
    await due[asked].fn()
    asked += 1
  }
  return { asked, result, due, stop }
}

test('the wait asks every three seconds, at most two hundred times', async () => {
  const never = await drive(async () => false)
  assert.deepEqual([never.asked, never.result, never.due[0].ms], [POLL_TRIES, false, POLL_MS])
  let count = 0
  const third = await drive(async () => { count += 1; if (count < 3) throw new Error('offline'); return true })
  assert.deepEqual([third.asked, third.result], [3, true])
})

test('a closed page hears nothing', async () => {
  const due = []
  const stop = waitForEntitlement({ entitled: async () => true, done: () => assert.fail('stopped'), setTimer: (fn) => { due.push(fn); return 1 }, clearTimer: () => {} })
  stop()
  await due[0]()
})
