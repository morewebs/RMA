import assert from 'node:assert/strict'
import test from 'node:test'
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { createServer } from 'vite'
import { featureViews } from '../vite.features.js'
import { DEFAULT_SHORTCUTS, SHORTCUTS, SIDEBAR_TOOL_GROUPS, isSidebarTool, moreTools, moveSidebarShortcut, sidebarShortcuts, splitShortcuts, withLoneTool } from './sidebar-tools.js'
import { currentView } from './moved-views.js'

test('secondary tools live in Work or Setup and every destination is unique', () => {
  const [work, setup] = SIDEBAR_TOOL_GROUPS
  assert.equal(work.label, 'Work')
  assert.deepEqual(work.items.map(({ id }) => id), ['board', 'issues', 'files', 'terminal'])
  assert.equal(setup.label, 'Setup')
  assert.deepEqual(setup.items.map(({ id }) => id), ['automations', 'skills', 'plugins'])
  for (const { id } of [...work.items, ...setup.items]) assert.equal(isSidebarTool(id), true)
  for (const id of ['new', 'bots', 'machines', null]) assert.equal(isSidebarTool(id), false)
})

test('moving a shortcut across several positions preserves hidden and disabled rows', () => {
  const order = ['board', 'browser', 'issues', 'bots', 'skills', 'machines']
  const movable = ['board', 'bots', 'skills', 'machines']
  assert.deepEqual(moveSidebarShortcut(order, movable, 'board', 'machines'),
    ['bots', 'browser', 'issues', 'skills', 'machines', 'board'])
  assert.deepEqual(moveSidebarShortcut(order, movable, 'machines', 'board'),
    ['machines', 'browser', 'issues', 'board', 'bots', 'skills'])
  assert.equal(moveSidebarShortcut(order, movable, 'board', 'issues'), order)
})

test('a saved shortcut to the Activity feed is the Board now, and only once', () => {
  assert.equal(currentView('feed'), 'board')
  assert.equal(currentView('issues'), 'issues')
  assert.deepEqual(sidebarShortcuts(['bots', 'feed', 'issues']), ['bots', 'board', 'issues'])
  assert.deepEqual(sidebarShortcuts(['board', 'feed']), ['board'])
})

test('Bots stays above the list and the other tools scroll, each in the order chosen', () => {
  assert.deepEqual(splitShortcuts(DEFAULT_SHORTCUTS), { fixed: ['bots'], scrolling: ['board', 'automations', 'skills', 'machines'] })
  assert.deepEqual(splitShortcuts(['machines', 'board']), { fixed: [], scrolling: ['machines', 'board'] }, 'Bots taken out stays out')
})

test('More holds the other destinations without a row, once, in the groups search uses', () => {
  const ids = (options) => moreTools(options).map(({ label, items }) => [label, items.map(({ id }) => id)])
  const places = Object.keys(SHORTCUTS).filter((id) => id !== 'automations' && id !== 'machines')
  const all = ids({})
  assert.deepEqual(all.map(([label]) => label), ['Work', 'Setup'])
  const listed = all.flatMap(([, items]) => items)
  assert.equal(new Set(listed).size, listed.length)
  for (const id of places) assert.ok(listed.includes(id), `${id} can be reached`)
  assert.ok(!listed.includes('plugins'), 'Skills & Plugins is one row')
  for (const id of places) assert.ok(!ids({ shown: [id] }).flatMap(([, items]) => items).includes(id), `${id} is not listed twice`)
  assert.deepEqual(moreTools({ shown: listed }), [], 'with nothing left there is no menu')
  assert.ok(!ids({ offered: (id) => id !== 'browser' }).flatMap(([, items]) => items).includes('browser'))
  for (const id of ['automations', 'machines']) assert.ok(!listed.includes(id), `${id} has a row or none`)
})

test('one place left stands where More would, and two or more stay behind it', () => {
  const only = [{ label: 'Work', items: [{ id: 'issues', label: 'Issues & pull requests' }] }]
  assert.deepEqual(withLoneTool(['board', 'machines'], only), { tools: ['board', 'machines', 'issues'], more: [] })
  const two = [{ label: 'Work', items: [{ id: 'issues', label: 'Issues & pull requests' }, { id: 'browser', label: 'Browser' }] }]
  assert.deepEqual(withLoneTool(['board'], two), { tools: ['board'], more: two })
  assert.deepEqual(withLoneTool(['board'], []), { tools: ['board'], more: [] })
})

test('sidebar combines skills and plugins and respects customized shortcuts', async (t) => {
  // The feature views plugin serves the glyphs SidebarTools reads beside its own.
  const vite = await createServer({ configFile: false, plugins: [featureViews()], server: { middlewareMode: true, hmr: false, watch: null },
    optimizeDeps: { noDiscovery: true }, oxc: { jsx: { runtime: 'automatic' } } })
  t.after(() => vite.close())
  const { default: Tools } = await vite.ssrLoadModule('/src/SidebarTools.jsx')
  const work = renderToStaticMarkup(createElement(Tools, { active: 'plugins' }))
  assert.match(work, /aria-current="page"[^>]*>.*Skills &amp; Plugins/)
  assert.match(work, /Bots.*Board.*Automations.*Skills/)
  assert.doesNotMatch(work, /Issues|Activity|Browser/)
  const custom = renderToStaticMarkup(createElement(Tools, {
    tools: ['issues', 'automations', 'browser'], onBrowser() {}, browserOpen: true,
  }))
  assert.match(custom, /Issues &amp; pull requests.*Automations.*Browser/)
  assert.match(custom, /aria-pressed="true"/)
  assert.doesNotMatch(custom, /Skills|Bots|Board/)
  assert.equal(renderToStaticMarkup(createElement(Tools, { tools: [] })), '')
  const more = (props) => renderToStaticMarkup(createElement(Tools, { tools: ['board'], more: moreTools({ shown: ['board'] }), onMore() {}, ...props }))
  assert.match(more({}), /class="side-tile sb-tool-tile" aria-haspopup="menu" aria-expanded="false">.*More/)
  assert.match(more({ active: 'issues' }), /class="side-tile sb-tool-tile on" aria-haspopup="menu"/, 'an open place without a row is in More')
  assert.doesNotMatch(more({ more: [] }), /More/)
  assert.doesNotMatch(renderToStaticMarkup(createElement(Tools, { paired: true })), /Board|Plugins/)
})
