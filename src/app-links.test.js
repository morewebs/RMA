import assert from 'node:assert/strict'
import test from 'node:test'
import { appLink } from './app-links.js'

test('each name and alias opens its page, whatever the case and slashes', () => {
  for (const [path, route] of [
    ['plans', 'plans'], ['offers', 'plans'], ['Pricing/', 'plans'], ['cloud', 'cloud'], ['team', 'bot-gallery'],
    ['HIRE', 'bot-gallery'], ['results', 'bot-results'], ['memory', 'memory-search'], ['bots', 'bots'],
    ['machines', 'machines'], ['whats-new', 'whats-new'],
  ]) {
    assert.deepEqual(appLink(`rma://${path}`), { route }, path)
    assert.deepEqual(appLink(`rma:///${path}?x=1#y`), { route }, path)
  }
  assert.deepEqual(appLink('rma:plans'), { route: 'plans' })
})

test('a settings tab opens only by an id that exists', () => {
  assert.deepEqual(appLink('rma://settings/startup'), { route: 'settings', section: 'startup' })
  assert.deepEqual(appLink('rma://settings/nope'), { route: null })
  assert.deepEqual(appLink('rma://settings/startup/extra'), { route: null })
})

test('pairing, signing in and unknown links only show the window', () => {
  for (const path of ['pair', 'signin', 'approve', 'constructor', '']) {
    assert.deepEqual(appLink(`rma://${path}`), { route: null }, path)
  }
  assert.equal(appLink('https://example.test/plans'), null)
  assert.equal(appLink(null), null)
})
