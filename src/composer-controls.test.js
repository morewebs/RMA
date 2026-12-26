import assert from 'node:assert/strict'
import test from 'node:test'
import { composerOpener } from './composer-controls.js'
import { selectCatalogModel } from './harness-carry.js'
import { pluginTitle } from './plugins.js'

test('a composer menu opens from its clicked button or the one of its kind that is on screen', () => {
  const visible = { getClientRects: () => [{}] }
  const app = { getClientRects: () => [{}] }
  const hidden = { getClientRects: () => [] }
  const disabled = { getClientRects: () => [{}], disabled: true }
  const root = {
    querySelectorAll: (selector) => ({
      '[data-picker="model"]': [hidden, disabled],
      '[data-picker="project"]': [hidden, visible],
      '[data-picker="harness"]': [hidden, app],
    })[selector] ?? [],
  }
  assert.equal(composerOpener(root, 'model'), null)
  assert.equal(composerOpener(root, 'project'), visible, 'the headline or the line on top of the box, whichever shows')
  assert.equal(composerOpener(root, 'harness'), app)
  assert.equal(composerOpener(root, 'model', visible), visible)
  assert.equal(composerOpener(null, 'model'), null)
})

test('catalog updates preserve a usable selection, then prefer the App default', () => {
  const catalog = [{ model: 'first' }, { model: 'default', is_default: true }]
  assert.equal(selectCatalogModel(catalog, 'first'), 'first')
  assert.equal(selectCatalogModel(catalog, 'stale'), 'default')
  assert.equal(selectCatalogModel([catalog[0]], null), 'first')
  assert.equal(selectCatalogModel([], 'typed-model'), 'typed-model')
  assert.equal(selectCatalogModel(catalog, null, { foreign: true }), null, 'the list of another sign-in chooses nothing')
  assert.equal(selectCatalogModel(catalog, 'stale', { foreign: true }), 'stale')
})

test('Kilo leaves model choice with the App when the catalog has no default', () => {
  const options = { fallbackToFirst: false }
  const catalog = [{ model: 'provider/first' }, { model: 'provider/second' }]
  assert.equal(selectCatalogModel(catalog, null, options), null)
  assert.equal(selectCatalogModel(catalog, 'stale', options), null)
  assert.equal(selectCatalogModel(catalog, 'provider/second', options), 'provider/second')
})

test('catalog titles distinguish IDs from names and keep existing capitalization', () => {
  assert.equal(pluginTitle('  runway-dev  '), 'Runway Dev')
  assert.equal(pluginTitle('MCP Inspector'), 'MCP Inspector')
  assert.equal(pluginTitle('équipe_sync'), 'Équipe Sync')
  assert.equal(pluginTitle(null), '')
})
