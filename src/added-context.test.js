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

test('how to add a server has a name of its own', () => {
  const now = { conversation: { parts: [{ part: 'server_setup', chars: 44 }], tool_results: 0 } }
  assert.deepEqual(addedRows(now), [['server setup', 11]])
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

const card = (props) => renderToStaticMarkup(createElement(ContextRing, { used: 5000, window: 200000, app: 'Codex', ...props }))

test('the context card splits what is used between the chat and RMA', () => {
  const html = card({ added: addedRows(sizes) })
  assert.match(html, /195k tokens left/)
  assert.match(html, /5k of 200k used/)
  assert.match(html, /<dt>Chat and Codex<\/dt><dd>~1.3k<\/dd>/)
  assert.match(html, /<dt>Added by RMA<\/dt><dd>~3.7k<\/dd>/)
  assert.match(html, /<dt>tool results<\/dt><dd>~2k<\/dd>/)
  assert.match(html, /<dt>everything else<\/dt><dd>~110<\/dd>/)
  for (const added of [[], null]) assert.doesNotMatch(card({ added }), /Added by RMA/)
})

test('an estimate larger than the reported size never passes it', () => {
  const html = card({ used: 1000, added: addedRows(sizes) })
  assert.match(html, /<dt>Added by RMA<\/dt><dd>~1k<\/dd>/)
  assert.match(html, /<dt>Chat and Codex<\/dt><dd>~0<\/dd>/)
})

test('the card offers Compact only where the App can do it, and says when it must wait', () => {
  assert.doesNotMatch(card({}), />Compact</)
  assert.match(card({ onSummarize() {} }), /Frees up room/)
  assert.match(card({ onSummarize() {}, wait: 'Available soon.' }), /Available soon\.<\/p><button[^>]*disabled/)
})

test('a chat with no true size says so', () => {
  assert.match(card({ used: null }), /Not measured yet/)
  assert.match(card({ used: null, summarized: true }), /Chat compacted/)
  assert.match(card({ window: null }), /Codex has not said how much fits/)
})
