import assert from 'node:assert/strict'
import test from 'node:test'
import { GAP_MS, createLiveWork, workLine } from './live-work.js'

const row = (id, more = {}) => ({ id, title: `Chat ${id}`, harness: 'claude', status: 'working', attention: null, updatedAt: 1, ...more })
const chats = {
  a: { timeline: [
    { kind: 'user', turn: 2 },
    { kind: 'tool', turn: 2, name: 'Read', input: { file_path: '/x/app.css' }, result: 'ok', startedAt: 500 },
    { kind: 'tool', turn: 2, name: 'Bash', input: { command: 'npm test' }, result: null, startedAt: 900 },
  ] },
}

test('one chat says its step and when its turn began, and several say how many', () => {
  const opened = new Set(['a', 'b'])
  const one = workLine({ rows: [row('a'), row('c')], chats, opened })
  assert.equal(one.title, 'Chat a')
  assert.match(one.text, /npm test/)
  assert.deepEqual([one.count, one.since, one.chat], [1, 500, 'a'])
  assert.deepEqual(workLine({ rows: [row('a'), row('b', { updatedAt: 5 })], chats, opened }),
    { title: '2 chats are working', text: 'Chat b, Chat a', count: 2, since: 0, chat: 'b' })
  assert.equal(workLine({ rows: [row('b')], chats: {}, opened }).text, 'Thinking')
})

test('only chats opened on this phone that really work are followed', () => {
  const opened = new Set(['a'])
  for (const more of [{ status: 'idle' }, { attention: { id: 'r' } }, { offline: true }, { archived: true }]) {
    assert.equal(workLine({ rows: [row('a', more), row('b')], chats, opened }), null)
  }
})

test('privacy mode keeps the chat out of it', () => {
  const line = workLine({ rows: [row('a')], chats, opened: new Set(['a']), hideNames: true })
  assert.deepEqual([line.title, line.text], ['Claude Code', 'Working'])
})

test('a start and an end go at once, and steps between them wait their turn', () => {
  let clock = 0
  let later = null
  const said = []
  const live = createLiveWork((line, first) => said.push([line.count ? line.text : null, first]), {
    now: () => clock, setTimeout: (fn, ms) => { later = { fn, ms }; return 1 }, clearTimeout: () => { later = null },
  })
  const at = (command, status = 'working') => live.update({
    rows: [row('a', { status })], visible: ['a'],
    chats: { a: { timeline: [{ kind: 'tool', turn: 1, name: 'Bash', input: { command }, result: null, startedAt: 1 }] } },
  })
  at('one')
  clock = 100
  at('two')
  at('three')
  assert.equal(said.length, 1)
  assert.equal(later.ms, GAP_MS - 100)
  clock = GAP_MS
  later.fn()
  assert.match(said[1][0], /three/)
  assert.equal(said[1][1], false)
  clock += 10
  at('three', 'idle')
  assert.deepEqual(said[2], [null, false])
  at('three', 'idle')
  assert.equal(said.length, 3)
})
