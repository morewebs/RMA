import assert from 'node:assert/strict'
import test from 'node:test'
import { planOf, planTitle } from './plan.js'

test('the title is the first line with words, without heading marks', () => {
  assert.equal(planTitle('# My plan\n\n1. go'), 'My plan')
  assert.equal(planTitle('\n\n  ## Steps\nx'), 'Steps')
  assert.equal(planTitle(''), 'Plan')
})

test('only a plan request has a plan', () => {
  assert.equal(planOf('ExitPlanMode', { plan: 'p' }), 'p')
  assert.equal(planOf('ExitPlanMode', {}), null)
  assert.equal(planOf('Bash', { plan: 'p' }), null)
})
