import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import {
  DEFAULT_INTEGRATION_LEVEL,
  allowsIntegrations,
  integrationLevelOf,
  isDirectMode,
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
  assert.equal(normalizeIntegrationLevel('Ultra'), 'standard', 'the retired level is Standard')
})

test('capability predicates tell Direct from everything else', () => {
  assert.equal(integrationLevelOf(null), 'standard')
  assert.equal(isDirectMode({ integration_level: 'direct' }), true)
  assert.equal(allowsIntegrations({ integration_level: 'direct' }), false)

  assert.equal(isDirectMode({ integration_level: 'standard' }), false)
  assert.equal(allowsIntegrations({ integration_level: 'standard' }), true)

  assert.equal(isDirectMode({ integration_level: 'ultra' }), false)
  assert.equal(allowsIntegrations({ integration_level: 'ultra' }), true)
})

test('Direct mode hides integration-only sidebar tools while preserving core navigation', () => {
  const tools = ['bots', 'board', 'issues', 'automations', 'skills', 'machines', 'browser']
  assert.deepEqual(visibleToolsForMode(tools, { integration_level: 'standard' }), tools)
  assert.deepEqual(visibleToolsForMode(tools, { integration_level: 'ultra' }), tools)
  assert.deepEqual(visibleToolsForMode(tools, { integration_level: 'direct' }), [
    'issues',
    'machines',
    'browser',
  ])
})

test('Settings > Apps holds the one switch, and says what it turns off', () => {
  const read = (name) => readFileSync(new URL(name, import.meta.url), 'utf8')
  const section = read('./IntegrationModeSection.jsx')
  assert.match(section, /setIntegrationMode\(direct \? 'standard' : 'direct'\)/)
  assert.match(section, /data-stg="integration-mode-selector"/)
  assert.match(section, /Use Apps without RMA’s tools/)
  assert.match(section, /Turns off worker chats, plugins, MCP servers, browser tools and switching Apps in a chat/)
  assert.doesNotMatch(section, /\bharness(es)?\b|\u2014|\bultra\b/i)
  const apps = read('./settings-pages/Apps.jsx')
  assert.ok(apps.indexOf('<IntegrationModeSection') < apps.indexOf('<AppsManager'), 'above the Apps')
  assert.doesNotMatch(read('./TitleBar.jsx'), /ultra/i)
})
