import assert from 'node:assert/strict'
import { after, before, test } from 'node:test'
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { createServer } from 'vite'
import { addedRows, addedTokens } from './added-context.js'
import { statusRows } from './slash-actions.js'

const sizes = {
  messages: 4,
  last: [],
  conversation: {
    parts: [
      { part: 'bot_brief', chars: 4000 },
      { part: 'plugin_opening', plugin: 'a@local', chars: 100 },
      { part: 'plugin_context', plugin: 'b@local', chars: 300 },
      { part: 'from_a_newer_daemon', chars: 40 },
    ],
    tool_results: 8000,
  },
  total: { parts: [{ part: 'bot_brief', chars: 90000 }], tool_results: 90000 },
  tool_list: 2400,
}

test('what the conversation holds now is counted, in tokens, largest first', () => {
  const rows = addedRows(sizes)
  assert.deepEqual(rows, [
    ['tool results', 2000],
    ['bot brief', 1000],
    ['tool list', 600],
    ['plugins', 100],
    ['other', 10],
  ])
  assert.equal(addedTokens(rows), 3710)
})

test('a daemon that does not say is not read as nothing added', () => {
  for (const answer of [null, undefined, {}, { conversation: null }, { error: 'not found' }]) {
    assert.equal(addedRows(answer), null)
  }
  assert.equal(addedTokens(null), null)
  const none = addedRows({ conversation: { parts: [], tool_results: 0 }, tool_list: 0 })
  assert.equal(addedTokens(none), 0)
})

test('/status says what RMA added, and nothing when it is not known', () => {
  const chat = { harness: 'codex', context: { used: 5000, window: 200000 } }
  const row = (added) => statusRows(chat, { added }).find(([label]) => label === 'Added by RMA')
  assert.equal(row(null), undefined)
  assert.deepEqual(row(addedRows(sizes)), [
    'Added by RMA',
    'About 3,710 tokens: tool results 2,000, bot brief 1,000, tool list 600, plugins 100, other 10',
  ])
  assert.deepEqual(row([]), ['Added by RMA', 'About 0 tokens'])
})

let vite, ContextRing
before(async () => {
  vite = await createServer({ configFile: false, server: { middlewareMode: true, hmr: false, watch: null },
    optimizeDeps: { noDiscovery: true }, oxc: { jsx: { runtime: 'automatic' } } })
  ;({ default: ContextRing } = await vite.ssrLoadModule('/src/ContextRing.jsx'))
})
after(() => vite?.close())

test('the context card shows it beside the figure', () => {
  const card = (props) => renderToStaticMarkup(createElement(ContextRing, { used: 5000, window: 200000, ...props }))
  assert.match(card({ added: 3710 }), /<span>Added by RMA<\/span><span>~4k<\/span>/)
  assert.match(card({ added: 0 }), /Added by RMA/)
  assert.doesNotMatch(card({}), /Added by RMA/)
})
