import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import { SIDEBAR_TOOL_GROUPS, isSidebarTool } from './sidebar-tools.js'

test('secondary tools live in Work or Setup and every destination is unique', () => {
  const [work, setup] = SIDEBAR_TOOL_GROUPS
  assert.equal(work.label, 'Work')
  assert.deepEqual(work.items.map(({ id }) => id), ['board', 'feed', 'issues'])
  assert.equal(setup.label, 'Setup')
  assert.deepEqual(setup.items.map(({ id }) => id), ['automations', 'skills', 'plugins'])
  for (const { id } of [...work.items, ...setup.items]) assert.equal(isSidebarTool(id), true)
  for (const id of ['new', 'bots', 'machines', null]) assert.equal(isSidebarTool(id), false)
})

test('sidebar renders secondary tool actions only when the anchored menu is open', () => {
  const src = readFileSync(new URL('./SidebarTools.jsx', import.meta.url), 'utf8')
  assert.match(src, /aria-haspopup="menu" aria-expanded=\{Boolean\(anchor\)\}/)
  assert.match(src, /\{anchor && \(\s*<ContextMenu/)
  assert.match(src, /onSelect: \(\) => onSelect\(id\)/)
})
