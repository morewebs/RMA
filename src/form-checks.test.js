// The checks a form makes before it asks the daemon: each refuses only a shape
// the console is certain cannot work, so none can block a value the daemon
// would have taken.

import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { checkBaseUrl, checkMcpCommand, checkSource, exposureLine, isLoopbackHost, urlExposure } from './form-checks.js'

test('the base URL check still holds its rule', () => {
  assert.equal(checkBaseUrl('http://localhost:4000/v1'), null)
  assert.match(checkBaseUrl('localhost:4000'), /http:\/\/ or https:\/\//)
  assert.equal(checkBaseUrl(''), 'A base URL is required.')
})

test('an empty MCP command says it is required', () => {
  assert.equal(checkMcpCommand('npx -y @modelcontextprotocol/server-filesystem'), null)
  assert.equal(checkMcpCommand('   '), 'The command is required: the machine starts it exactly as written.')
  assert.equal(checkMcpCommand(null), 'The command is required: the machine starts it exactly as written.')
})

test('a folder field refuses a link, and lets a path through', () => {
  // A path (relative or not) may be right; a link certainly is not a folder.
  assert.equal(checkSource('folder', 'C:\\dev\\my-plugin'), null)
  assert.equal(checkSource('folder', '/home/you/plugin'), null)
  assert.equal(checkSource('folder', 'my-plugin'), null)
  assert.match(checkSource('folder', 'https://github.com/owner/plugin'), /a folder is a path/)
})

test('a repo is a link, an ssh address, or an owner/name, and a bare word is none', () => {
  for (const ok of [
    'https://github.com/owner/plugin',
    'git@github.com:owner/plugin.git',
    'owner/plugin',
  ]) {
    assert.equal(checkSource('git', ok), null, ok)
  }
  // The sentence names the thing the person is choosing (a marketplace), not
  // the developer's word for it (a repo).
  assert.match(checkSource('git', 'plugin'), /does not name a marketplace/)
  assert.match(checkSource('git', 'two words'), /does not name a marketplace/)
})

test('an archive is a link or an archive file, and nothing else', () => {
  assert.equal(checkSource('archive', 'https://example.com/plugin.zip'), null)
  assert.equal(checkSource('archive', 'C:\\tmp\\plugin.tar.gz'), null)
  assert.equal(checkSource('archive', 'plugin.zip'), null)
  assert.match(checkSource('archive', 'plugin'), /does not name an archive/)
})

test('an empty source asks for one, whatever the kind', () => {
  for (const kind of ['folder', 'git', 'archive']) {
    assert.equal(checkSource(kind, '   '), 'Say where the plugin is.')
  }
})

test('a base URL is trimmed, and an address with no host is refused', () => {
  // The cases the endpoint form used to keep in its own test file before the
  // rule moved here: whitespace around a good address is not a mistake, and a
  // scheme with nothing after it is not an address.
  assert.equal(checkBaseUrl(' https://gateway.example.com/openai/v1 '), null)
  assert.match(checkBaseUrl('gateway.example.com'), /http:\/\/ or https:\/\//)
  assert.equal(checkBaseUrl('   '), 'A base URL is required.')
  assert.equal(checkBaseUrl(null), 'A base URL is required.')
  assert.match(checkBaseUrl('http://'), /no host|not a URL/)
  assert.match(checkBaseUrl('http:// /v1'), /no host|not a URL/)
})

test('loopback names and addresses are this computer, look-alikes are not', () => {
  const cases = JSON.parse(readFileSync(new URL('./loopback-cases.json', import.meta.url), 'utf8'))
  for (const host of cases.loopback) assert.equal(isLoopbackHost(host), true, host)
  for (const host of cases.other) assert.equal(isLoopbackHost(host), false, host)
})

test('where an address sends what is typed', () => {
  const table = [
    ['', 'local'], ['   ', 'local'],
    ['localhost:11434', 'local'], ['http://127.0.0.1:1234/v1', 'local'], ['https://api.localhost', 'local'],
    ['[::1]:8000', 'local'], ['http://[::ffff:127.0.0.1]:80', 'local'], ['0.0.0.0:11434', 'local'],
    ['https://gw.example.com/v1', 'remote'], ['HTTPS://gw.example.com', 'remote'],
    ['http://192.168.1.20:11434', 'remote-http'], ['my-server:8080', 'remote-http'],
    ['http://localhost.example.com', 'remote-http'],
    ['http://user:pw@x', 'invalid'], ['https://user@host', 'invalid'], ['ftp://x', 'invalid'],
    ['javascript://x', 'invalid'], ['http://', 'invalid'], ['http://a b', 'invalid'],
  ]
  for (const [raw, want] of table) assert.equal(urlExposure(raw), want, JSON.stringify(raw))
})

test('the line under an address says what that means, and warns about a key in the clear', () => {
  assert.equal(exposureLine(''), null)
  assert.deepEqual(exposureLine('', { emptyIsLocal: true }), { tone: 'muted', text: 'Stays on this computer: the server runs here.' })
  assert.deepEqual(exposureLine('http://127.0.0.1:11434', { hasKey: true }), { tone: 'muted', text: 'Stays on this computer: the server runs here.' })
  assert.deepEqual(exposureLine('https://gw.example.com', { hasKey: true }), { tone: 'muted', text: 'Another machine: what you ask is sent to it.' })
  assert.deepEqual(exposureLine('http://10.0.0.5'), { tone: 'muted', text: 'Another machine over plain http: what you ask travels unencrypted.' })
  assert.deepEqual(exposureLine('http://10.0.0.5', { hasKey: true }), { tone: 'warn', text: 'The key would travel unencrypted to another machine. Use https://, or a server on this computer.' })
  assert.deepEqual(exposureLine('ftp://x'), { tone: 'error', text: 'Not a valid http:// or https:// address.' })
  // A value the App fills in from the environment is not an address to judge.
  assert.equal(exposureLine('{env:GATEWAY_URL}'), null)
})

test('every base URL form says where the text goes', () => {
  const read = (file) => readFileSync(new URL(file, import.meta.url), 'utf8')
  assert.match(read('./EndpointManager.jsx'), /<ExposureHint url=\{form\.baseUrl\}/)
  assert.equal(read('./AppProvidersEditor.jsx').match(/<ExposureHint /g)?.length, 3)
  const css = read('./exposure-hint.css')
  assert.match(css, /min-height: 2lh/)
  assert.doesNotMatch(css, /#[0-9a-f]{3,8}\b|rgba?\(/i)
})
