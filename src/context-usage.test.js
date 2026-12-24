import assert from 'node:assert/strict'
import { after, before, test } from 'node:test'
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { createServer } from 'vite'
import { readContextUsage } from './context-usage.js'

const answer = {
  used: 130_000,
  window: 400_000,
  auto_compact: { enabled: true, chosen: 400_000, can_change: true },
  parts: [
    { id: 'skills', name: 'Skills', tokens: 10_000, kind: 'used', items: [{ name: 'review', tokens: 300 }] },
    { id: 'messages', name: 'Messages', tokens: 120_000, kind: 'used' },
    { id: 'agents', name: 'Agents', tokens: 0, kind: 'used' },
    { id: 'mcp_tools_deferred', name: 'MCP tools (deferred)', tokens: 90_000, kind: 'deferred', items: [{ name: 'browser', tokens: 90_000, count: 44 }] },
    { id: 'autocompact_buffer', name: 'Autocompact buffer', tokens: 33_000, kind: 'buffer' },
    { id: 'free_space', name: 'Free space', tokens: 237_000, kind: 'free' },
  ],
}

test('parts are listed largest first, and what is not in use is kept apart', () => {
  const usage = readContextUsage(answer)
  assert.deepEqual(usage.parts.map((part) => part.id), ['messages', 'skills'])
  assert.deepEqual(usage.deferred.map((part) => part.name), ['MCP tools'])
  assert.equal(usage.reserved, 33_000)
  assert.equal(usage.left, 237_000, 'the room kept for summarizing is not room for the chat')
})

test('an App that reports nothing gives no reading', () => {
  for (const none of [null, undefined, {}, { parts: [], window: 0, used: 0 }, { error: 'not found' }]) {
    assert.equal(readContextUsage(none), null)
  }
})

let vite, ContextRing
before(async () => {
  vite = await createServer({ configFile: false, server: { middlewareMode: true, hmr: false, watch: null },
    optimizeDeps: { noDiscovery: true }, oxc: { jsx: { runtime: 'automatic' } } })
  ;({ default: ContextRing } = await vite.ssrLoadModule('/src/ContextRing.jsx'))
})
after(() => vite?.close())

const card = (props) => renderToStaticMarkup(createElement(ContextRing, { used: 5, window: 1_000_000, app: 'Claude Code', onAutoCompact() {}, ...props }))

test('the App\'s own figures win over the last turn\'s', () => {
  const html = card({ usage: readContextUsage(answer) })
  assert.match(html, /237k tokens left/)
  assert.match(html, /130k of 400k used/)
  assert.match(html, /nc-ring-count">33%/)
  assert.match(html, /Loaded only when needed/)
  assert.match(html, /44 tools/)
})

test('the size to summarize at is a choice only where the setting decides', () => {
  assert.match(card({ usage: readContextUsage(answer) }), /aria-pressed="true">400k</)
  const fixed = { ...answer, auto_compact: { ...answer.auto_compact, can_change: false } }
  assert.doesNotMatch(card({ usage: readContextUsage(fixed) }), /Auto-compact at/)
  const own = { ...answer, auto_compact: { ...answer.auto_compact, chosen: 250_000 } }
  assert.match(card({ usage: readContextUsage(own) }), /aria-pressed="true">250k</)
})
