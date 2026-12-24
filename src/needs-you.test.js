import assert from 'node:assert/strict'
import test from 'node:test'

import { BASE_TITLE, attentionForSession, attentionTitle, isWaiting, needsYou } from './needs-you.js'

// The rows the sidebar builds: the live status of a chat on screen, the status
// the poll carried for it, and when it last said anything.
const row = (id, liveStatus, polledStatus, updatedAt, extra = {}) => ({
  id,
  liveStatus,
  polledStatus,
  updatedAt,
  ...extra,
})

test('a chat is waiting when either the live status or the poll says so', () => {
  assert.equal(isWaiting('waiting', 'waiting'), true)
  assert.equal(isWaiting('waiting', 'running'), true, 'the fresher live status answers')
  assert.equal(isWaiting(null, 'waiting'), true, 'an unopened chat is only in the poll')
  assert.equal(isWaiting(undefined, 'waiting'), true)
})

test('a running or stopped chat is not waiting, even when the poll lags', () => {
  assert.equal(isWaiting('running', 'waiting'), false, 'answered, so the poll beat is stale')
  assert.equal(isWaiting('stopped', 'waiting'), false)
  assert.equal(isWaiting('idle', 'idle'), false)
  assert.equal(isWaiting(null, null), false)
  assert.equal(isWaiting(undefined, undefined), false)
})

test('only waiting chats are listed, oldest wait first', () => {
  const rows = [
    row('c', null, 'waiting', 3000),
    row('a', 'waiting', 'waiting', 1000),
    row('b', 'running', 'running', 2000),
    row('d', null, 'waiting', 2000),
  ]
  const needs = needsYou(rows)
  assert.deepEqual(
    needs.chats.map((c) => c.id),
    ['a', 'd', 'c'],
    'the first question asked is the one starving',
  )
  assert.equal(needs.count, 3)
})

test('two waits on the same beat keep a stable order', () => {
  const rows = [row('z', null, 'waiting', 4000), row('m', null, 'waiting', 4000)]
  assert.deepEqual(
    needsYou(rows).chats.map((c) => c.id),
    ['m', 'z'],
    'ties break by id, never by poll order',
  )
  assert.deepEqual(
    needsYou([...rows].reverse()).chats.map((c) => c.id),
    ['m', 'z'],
    'the same answer whichever way the poll listed them',
  )
})

test('a copy whose device is away is left out', () => {
  const rows = [
    row('copy', null, 'waiting', 1000, { offline: true }),
    row('here', null, 'waiting', 2000),
  ]
  const needs = needsYou(rows)
  assert.deepEqual(needs.chats.map((c) => c.id), ['here'])
  assert.equal(needs.count, 1)
})

test('a waiting chat on another device that is still reachable stays in', () => {
  // Its harness is holding a question open right now, and the console
  // forwards the answer to the device running the chat, so a person here can
  // settle it. Only a row whose device is away is dropped.
  const rows = [
    row('remote', null, 'waiting', 1000, { offline: false, executor: 'dev-box' }),
    row('here', null, 'waiting', 2000),
  ]
  const needs = needsYou(rows)
  assert.deepEqual(needs.chats.map((c) => c.id), ['remote', 'here'], 'oldest wait first, both of them')
  assert.equal(needs.count, 2)
})

test('nothing waiting is an empty list, not a header', () => {
  assert.deepEqual(needsYou([]), { chats: [], count: 0 })
  assert.deepEqual(needsYou(undefined), { chats: [], count: 0 })
  assert.deepEqual(needsYou([row('a', 'running', 'running', 10)]), { chats: [], count: 0 })
})

test('a malformed row cannot break the list', () => {
  const rows = [null, undefined, {}, row('a', null, 'waiting', undefined)]
  const needs = needsYou(rows)
  assert.deepEqual(needs.chats.map((c) => c.id), ['a'])
  assert.equal(needs.count, 1)
})

const question = { id: 'db', kind: 'question', since: 10, count: 1, text: 'Which database?' }
const snapshot = { status: 'waiting', updated_at: 20, attention: question }
const liveItem = (extra = {}) => ({
  id: 'db', kind: 'decision', decisionKind: 'question', pending: true, requestedAt: 10,
  request: { question: 'Which database?' }, ...extra,
})

test('a waiting chat keeps its original place when unrelated activity updates it', () => {
  const rows = [
    row('approval', null, 'waiting', 90, { attention: { kind: 'approval', since: 25 } }),
    row('question', null, 'waiting', 100, { attention: question }),
    row('already done', 'waiting', 'waiting', 120, { attention: null }),
  ]
  assert.deepEqual(needsYou(rows).chats.map(c => c.id), ['question', 'approval'])
})

test('newer snapshots win over stale or partially hydrated chat views', () => {
  assert.deepEqual(attentionForSession(snapshot, { status: 'idle', foldedAt: 19 }), question)
  assert.deepEqual(attentionForSession(snapshot, { status: 'waiting', foldedAt: 21, timeline: [] }), question)
  assert.equal(attentionForSession({ ...snapshot, attention: null }, { status: 'waiting', foldedAt: 20 }), null)
})

test('live resolution removes a stale blocker without hiding the next one', () => {
  const settled = liveItem({ pending: false })
  const optional = liveItem({ id: 'optional', request: { openremote_nonblocking_question: true } })
  const approval = liveItem({ id: 'run', decisionKind: 'approval', requestedAt: 15,
    request: { command: 'private command payload' } })
  const live = (timeline) => ({ status: 'waiting', foldedAt: 21, timeline })
  assert.equal(attentionForSession(snapshot, live([settled, optional])), null)
  assert.deepEqual(attentionForSession(snapshot, live([settled, optional, approval])), {
    id: 'run', kind: 'approval', since: 15, count: 1, text: null,
  })
})

test('a subagent that waits is listed while the chat works on its own turn', () => {
  const childs = liveItem({ request: { question: 'Which database?', openremote_from_subagent: true } })
  const working = (timeline) => ({ status: 'running', foldedAt: 21, timeline })
  assert.equal(attentionForSession(snapshot, working([childs])).id, 'db')
  assert.equal(attentionForSession({ ...snapshot, attention: null }, working([childs])).id, 'db')
  assert.equal(attentionForSession(snapshot, working([liveItem()])), null, "the chat's own is settled")
  assert.equal(attentionForSession(snapshot, { ...working([childs]), status: 'stopped' }), null)
  // The transcript has not reached the request yet: the list says whose it is.
  const listed = { ...question, from_subagent: true }
  assert.equal(attentionForSession({ ...snapshot, attention: listed }, working([])), listed)
  assert.equal(attentionForSession(snapshot, working([])), null)
})

test('event order beats wall time when a request resolves on the same tick', () => {
  const list = { ...snapshot, attention_head: 42 }
  const chat = { status: 'waiting', foldedAt: 20, foldedSeq: 42, timeline: [liveItem({ pending: false })] }
  assert.equal(attentionForSession(list, chat), null)
  assert.equal(attentionForSession(list, { ...chat, foldedSeq: 41, foldedAt: 99 }), question)
})

test('older chat lists get an honest placeholder until a transcript is available', () => {
  const legacy = { status: 'waiting', updated_at: 21 }
  assert.deepEqual(attentionForSession(legacy), { kind: 'request', since: 21, count: 1 })
  assert.deepEqual(attentionForSession(legacy, {
    status: 'waiting', foldedAt: 20, timeline: [liveItem()],
  }), question)
})

test('the title carries the counts only while the window is not looked at', () => {
  assert.equal(attentionTitle('RMA', 0, 0, false), 'RMA')
  assert.equal(attentionTitle('RMA', 2, 3, true), 'RMA', 'looking clears it')
  assert.equal(attentionTitle('RMA', 2, 0, false), '2 waiting - RMA')
  assert.equal(attentionTitle('RMA', 1, 0, false), '1 waiting - RMA')
  assert.equal(attentionTitle('RMA', 1, 1, false), '1 waiting, 1 unread - RMA')
  assert.equal(
    attentionTitle('RMA', 2, 3, false),
    '2 waiting, 3 unread - RMA',
    'waiting and unread are different facts, and the title names both',
  )
  assert.equal(attentionTitle('RMA', 0, 3, false), '3 unread - RMA')
})

test('the title is never invented when the document has none', () => {
  assert.equal(attentionTitle('', 0, 0, true), '', 'nothing to say, nothing touched')
  assert.equal(attentionTitle('', 2, 0, false), `2 waiting - ${BASE_TITLE}`)
  assert.equal(attentionTitle('', 0, 4, false), `4 unread - ${BASE_TITLE}`)
  assert.equal(attentionTitle(undefined, 0, 0, false), '')
  assert.equal(attentionTitle(null, 1, 0, false), `1 waiting - ${BASE_TITLE}`)
})

test('a count that is not a number reads as nothing to say', () => {
  assert.equal(attentionTitle('RMA', undefined, undefined, false), 'RMA')
  assert.equal(attentionTitle('RMA', Number.NaN, 0, false), 'RMA')
  assert.equal(attentionTitle('RMA', -1, 0, false), 'RMA')
  assert.equal(attentionTitle('RMA', 0, -3, false), 'RMA')
  assert.equal(attentionTitle('RMA', 2.7, 0, false), '2 waiting - RMA', 'a count is whole')
})
