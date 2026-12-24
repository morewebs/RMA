import assert from 'node:assert/strict'
import test from 'node:test'
import { webLink } from '../../platform.js'
import { assistants, serverName } from './steps.js'

const link = 'https://api.example.test/v1/openremote/mcp/mcp_1234'

test('a computer name becomes one every assistant accepts', () => {
  assert.equal(serverName("Alex's  MacBook Pro (2)"), 'alex-s-macbook-pro-2')
  assert.equal(serverName('Büro'), 'buro')
  assert.equal(serverName('; rm -rf / &'), 'rm-rf')
  for (const none of ['電腦', '', null]) assert.equal(serverName(none), 'my-computer')
  assert.ok(serverName('a'.repeat(39) + ' long').length <= 40 && !serverName('a'.repeat(39) + ' long').endsWith('-'))
})

test('what is copied for Cursor and Claude Code holds the link and is well formed', () => {
  const rows = Object.fromEntries(assistants(link, 'Studio PC').map((row) => [row.id, row]))
  assert.deepEqual(JSON.parse(rows.cursor.code.text), { mcpServers: { 'studio-pc': { url: link } } })
  assert.equal(rows['claude-code'].code.text, `claude mcp add --transport http --scope user studio-pc ${link}`)
  for (const { code, steps } of Object.values(rows)) if (code) assert.ok(code.after < steps.length)
})

test('every page a button opens is a web address the app will open', () => {
  const pages = assistants(link, 'x').flatMap(({ open }) => open?.url ?? [])
  assert.ok(pages.length >= 4)
  for (const url of pages) assert.equal(webLink(url), url)
})
