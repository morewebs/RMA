import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { renderMarkdown } from './markdown.js'

const read = (name) => readFileSync(new URL(name, import.meta.url), 'utf8').replace(/\r\n/g, '\n')

test('a code block gets a copy button only where its clicks are taken', () => {
  const block = '```js\nif (a < b) run()\n```'
  assert.equal(renderMarkdown(block), '<pre class="md-pre" dir="ltr"><code>if (a &lt; b) run()</code></pre>')
  const copied = renderMarkdown(block, { copy: true })
  assert.match(copied, /<div class="md-pre-box"><pre class="md-pre" dir="ltr"><code>if \(a &lt; b\) run\(\)<\/code><\/pre><button type="button" class="md-copy" data-copy-code aria-label="Copy code"/)
  assert.match(renderMarkdown('```\nhalf', { live: true, copy: true }), /data-copy-code/, 'a block still being written has its button already')
  const chat = read('ChatView.jsx')
  assert.match(chat, /renderMarkdown\(text, \{ live, copy, pictures: live && pictures \}\)/)
  assert.match(chat, /onClick=\{copy \? copyCode : undefined\}/)
})

test('copy shows on hover, on focus and always on touch, and nothing moves for it', () => {
  const css = read('reply-tools.css')
  assert.match(css, /\.cv-copy \{ position: absolute;/)
  assert.match(css, /:is\(:focus-visible, \[data-done\]\) \{ opacity: 1; \}/)
  assert.match(css, /@media \(hover: none\), \(pointer: coarse\) \{\n  \.cv-copy, \.md-copy \{ opacity: 1; \}/)
  assert.match(css, /\.cv-latest \{\n  position: absolute;/)
  assert.match(css, /prefers-reduced-motion: no-preference/)
  assert.doesNotMatch(css.replace(/@media \(prefers-reduced-motion[\s\S]*$/, ''), /transition/)
  const chat = read('ChatView.jsx')
  // A reply being written stands where it will stand when it is done.
  assert.match(chat, /<Reply key=\{item\.id\}>\n\s*<MarkdownBody\n\s*text=\{item\.text\}\n\s*live/)
  assert.match(chat, /<Reply key=\{item\.id\} text=\{item\.text\}>/)
})

test('approval cards are as wide as the message box', () => {
  assert.doesNotMatch(read('chatview.css').match(/\.cv-input-panel \{[^}]*\}/)[0], /max-width/)
  assert.match(read('BotSurfaces.css'), /\.cv-composer > :is\(\.bs-chat-approvals, \.bs-allowances-bar\) \{[^}]*max-width: var\(--cv-measure\)/)
})
