import assert from 'node:assert/strict'
import test from 'node:test'
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { createServer } from 'vite'
import { featureViews } from '../vite.features.js'
import { SIDEBAR_TOOL_GROUPS, isSidebarTool, moveSidebarShortcut } from './sidebar-tools.js'

test('secondary tools live in Work or Setup and every destination is unique', () => {
  const [work, setup] = SIDEBAR_TOOL_GROUPS
  assert.equal(work.label, 'Work')
  assert.deepEqual(work.items.map(({ id }) => id), ['board', 'feed', 'issues'])
  assert.equal(setup.label, 'Setup')
  assert.deepEqual(setup.items.map(({ id }) => id), ['automations', 'skills', 'plugins'])
  for (const { id } of [...work.items, ...setup.items]) assert.equal(isSidebarTool(id), true)
  for (const id of ['new', 'bots', 'machines', null]) assert.equal(isSidebarTool(id), false)
})

test('moving a shortcut across several positions preserves hidden and disabled rows', () => {
  const order = ['board', 'browser', 'feed', 'bots', 'skills', 'machines']
  const movable = ['board', 'bots', 'skills', 'machines']
  assert.deepEqual(moveSidebarShortcut(order, movable, 'board', 'machines'),
    ['bots', 'browser', 'feed', 'skills', 'machines', 'board'])
  assert.deepEqual(moveSidebarShortcut(order, movable, 'machines', 'board'),
    ['machines', 'browser', 'feed', 'board', 'bots', 'skills'])
  assert.equal(moveSidebarShortcut(order, movable, 'board', 'feed'), order)
})

test('sidebar combines skills and plugins and respects customized shortcuts', async (t) => {
  // The feature views plugin serves the glyphs SidebarTools reads beside its own.
  const vite = await createServer({ configFile: false, plugins: [featureViews()], server: { middlewareMode: true, hmr: false, watch: null },
    optimizeDeps: { noDiscovery: true }, oxc: { jsx: { runtime: 'automatic' } } })
  t.after(() => vite.close())
  const { default: Tools } = await vite.ssrLoadModule('/src/SidebarTools.jsx')
  const work = renderToStaticMarkup(createElement(Tools, { active: 'plugins' }))
  assert.match(work, /aria-current="page"[^>]*>.*Skills &amp; Plugins/)
  assert.doesNotMatch(work, /Issues|Automations|Activity|Browser/)
  const custom = renderToStaticMarkup(createElement(Tools, {
    tools: ['issues', 'automations', 'browser'], onBrowser() {}, browserOpen: true,
  }))
  assert.match(custom, /Issues &amp; pull requests.*Automations.*Browser/)
  assert.match(custom, /aria-pressed="true"/)
  assert.doesNotMatch(custom, /Skills|Bots|Board/)
  assert.equal(renderToStaticMarkup(createElement(Tools, { tools: [] })), '')
  assert.doesNotMatch(renderToStaticMarkup(createElement(Tools, { paired: true })), /Board|Plugins/)
})
