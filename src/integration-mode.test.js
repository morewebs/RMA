import assert from 'node:assert/strict'
import test from 'node:test'
import {
  DEFAULT_INTEGRATION_LEVEL,
  INTEGRATION_LEVELS,
  allowsIntegrations,
  integrationLevelOf,
  isDirectMode,
  isUltraMode,
  normalizeIntegrationLevel,
  visibleToolsForMode,
} from './integration-mode.js'

test('integration level defaults to standard and normalizes input safely', () => {
  assert.equal(DEFAULT_INTEGRATION_LEVEL, 'standard')
  assert.equal(normalizeIntegrationLevel(undefined), 'standard')
  assert.equal(normalizeIntegrationLevel(null), 'standard')
  assert.equal(normalizeIntegrationLevel('unknown'), 'standard')
  assert.equal(normalizeIntegrationLevel('DIRECT'), 'direct')
  assert.equal(normalizeIntegrationLevel(' standard '), 'standard')
  assert.equal(normalizeIntegrationLevel('Ultra'), 'ultra')
})

test('capability predicates identify Direct, Standard, and Ultra modes', () => {
  assert.equal(integrationLevelOf(null), 'standard')
  assert.equal(isDirectMode({ integration_level: 'direct' }), true)
  assert.equal(allowsIntegrations({ integration_level: 'direct' }), false)
  assert.equal(isUltraMode({ integration_level: 'direct' }), false)

  assert.equal(isDirectMode({ integration_level: 'standard' }), false)
  assert.equal(allowsIntegrations({ integration_level: 'standard' }), true)
  assert.equal(isUltraMode({ integration_level: 'standard' }), false)

  assert.equal(isDirectMode({ integration_level: 'ultra' }), false)
  assert.equal(allowsIntegrations({ integration_level: 'ultra' }), true)
  assert.equal(isUltraMode({ integration_level: 'ultra' }), true)
})

test('Direct mode hides integration-only sidebar tools while preserving core navigation', () => {
  const tools = ['bots', 'board', 'feed', 'issues', 'automations', 'skills', 'machines', 'browser']
  assert.deepEqual(visibleToolsForMode(tools, { integration_level: 'standard' }), tools)
  assert.deepEqual(visibleToolsForMode(tools, { integration_level: 'ultra' }), tools)
  assert.deepEqual(visibleToolsForMode(tools, { integration_level: 'direct' }), [
    'feed',
    'issues',
    'machines',
    'browser',
  ])
})

test('user-facing integration mode copy uses App terminology and avoids em dashes', () => {
  assert.deepEqual(
    INTEGRATION_LEVELS.map((l) => l.id),
    ['direct', 'standard', 'ultra'],
  )
  for (const level of INTEGRATION_LEVELS) {
    const copy = [level.label, level.tagline, level.summary, ...level.highlights].join(' ')
    assert.doesNotMatch(copy, /\bharness(es)?\b/i)
    assert.doesNotMatch(copy, /\u2014/)
  }
})
