import assert from 'node:assert/strict'
import test from 'node:test'
import { addressesOf, isSource, pathOf, sameAddress, siteOf, trailOf, trailsOf } from './chat-sources.js'

const step = (id, name, input, result, more = {}) => ({ kind: 'tool', id, name, input, result, state: 'ok', ...more })
const reply = { kind: 'message', id: 'reply', role: 'agent' }

test('an address is said by its site and the rest of it', () => {
  assert.equal(siteOf('https://www.example.com/a'), 'example.com')
  assert.equal(siteOf('not an address'), '')
  assert.equal(pathOf('https://example.com/'), '')
  assert.equal(pathOf('https://example.com/a%20b?q=1'), '/a b?q=1')
  assert.equal(pathOf('https://example.com/%E0%A4%A'), '')
})

test('two mentions of one page are one source', () => {
  assert.equal(sameAddress('https://www.example.com/a/#part'), sameAddress('https://example.com/a'))
  assert.notEqual(sameAddress('https://example.com/a?x=1'), sameAddress('https://example.com/a?x=2'))
})

test('an address on this computer or its network is not a source', () => {
  for (const url of ['http://localhost:5173/', 'http://127.0.0.1/', 'http://192.168.1.4/', 'http://172.20.0.2/', 'http://[::1]/', 'http://nas.local/', 'http://box/']) {
    assert.equal(isSource(url), false, url)
  }
  for (const url of ['https://example.com/', 'http://172.40.0.2/', 'https://localhost.example.com/']) assert.equal(isSource(url), true, url)
})

test('a page is marked opened only when a tool went to it', () => {
  const url = 'https://example.com/tides'
  const trail = (...steps) => trailOf([...steps, reply], 'reply', url)
  assert.equal(trail(step('a', 'WebFetch', { url }, 'text')), 'opened')
  assert.equal(trail(step('a', 'Bash', { command: `curl -s ${url}` }, 'text')), 'opened')
  assert.equal(trail(step('a', 'web_search', { query: 'tides' }, `Opened ${url}`)), 'opened')
  assert.equal(trail(step('a', 'WebSearch', { query: 'tides' }, `Tides - ${url}.`)), 'found')
  assert.equal(trail(step('a', 'Bash', { command: `echo ${url}` }, 'ok')), null, 'naming it in a command is not opening it')
  assert.equal(trail(step('a', 'Read', {}, 'nothing')), null)
})

test('a step that failed, has not finished, or came after the reply opened nothing', () => {
  const url = 'https://example.com/tides'
  assert.equal(trailOf([step('a', 'WebFetch', { url }, 'refused', { state: 'failed' }), reply], 'reply', url), null)
  assert.equal(trailOf([step('a', 'WebFetch', { url }, null), reply], 'reply', url), null)
  assert.equal(trailOf([reply, step('a', 'WebFetch', { url }, 'text')], 'reply', url), null)
})

test('several addresses are followed at once, each by its own record', () => {
  const steps = [step('a', 'WebSearch', {}, 'https://a.com https://b.com'), step('b', 'WebFetch', { url: 'https://a.com' }, 'https://a.com again'), reply]
  assert.deepEqual(trailsOf(steps, 'reply', ['https://a.com', 'https://b.com', 'https://c.com']), ['opened', 'found', null])
})

test('showing a link to the user is not reading it', () => {
  const url = 'https://example.com/tides'
  assert.equal(addressesOf(step('a', 'mcp__openremote__show', { url }, `Shown ${url}`)), null)
})
