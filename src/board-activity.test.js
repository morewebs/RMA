import assert from 'node:assert/strict'
import test from 'node:test'
import { boardActivity, buildBoardCards, countBoardActivity, filterBoardCards, groupCardsByStage } from './board.js'

const approval = { id: 'approve', kind: 'approval', since: 40, count: 1 }

function session(id, fields = {}) {
  return { id, title: id, status: 'idle', workspace: '/work/calendar', updated_at: 100, ...fields }
}

test('a manually moved approval stays in Needs you and sorts to the top of its stage', () => {
  const cards = buildBoardCards({
    sessions: [session('Later work', { updated_at: 200 }), session('Commit parser', { status: 'waiting', attention: approval })],
    projects: [{ id: 'calendar', folders: ['/work/calendar'] }],
    state: { overrides: { 'Commit parser': 'settled', 'Later work': 'settled' } },
  })
  assert.deepEqual(groupCardsByStage(cards).settled.map(card => card.id), ['Commit parser', 'Later work'])
  assert.equal(cards[1].derivedStage, 'review')
  assert.equal(cards[1].stage, 'settled')
  assert.equal(boardActivity(cards[1]), 'attention')
  assert.equal(countBoardActivity(filterBoardCards(cards, { projectId: 'calendar', query: 'parser' })).attention, 1)
  assert.deepEqual(countBoardActivity(filterBoardCards(cards, { projectId: 'other' })), { attention: 0, running: 0, unread: 0 })
  assert.deepEqual(filterBoardCards(cards, { activity: 'attention' }).map(card => card.id), ['Commit parser'])
})

test('a retirement from the newer stream clears stale Needs you even before the poll', () => {
  const input = {
    sessions: [session('parser', { status: 'waiting', attention_head: 10, attention: approval })],
    chats: { parser: { status: 'waiting', foldedSeq: 11, timeline: [{ kind: 'decision', id: 'approve', pending: false }] } },
  }
  const [retired] = buildBoardCards(input)
  assert.equal(boardActivity(retired), null)
  assert.equal(retired.stage, 'in_progress')
  input.chats.parser.foldedSeq = 9
  const [pending] = buildBoardCards(input)
  assert.equal(boardActivity(pending), 'attention')
})

test('a stored pin remains resettable when live activity independently reaches the same stage', () => {
  const [card] = buildBoardCards({
    sessions: [session('parser', { status: 'waiting', attention: approval })],
    state: { overrides: { parser: 'review' } },
  })
  assert.equal(card.stage, 'review')
  assert.equal(card.derivedStage, card.stage)
  assert.equal(card.overridden, true)
})

// A chat of a computer that is off has nothing to answer here, so it is not on the board.
test('examples without actionable attention do not become approvals from status alone', () => {
  const cards = buildBoardCards({
    sessions: [
      session('nonblocking', { status: 'waiting', executor: 'here', attention_head: 7, attention: null }),
      session('offline', { status: 'waiting', attention: approval, executor: 'away' }),
      session('archived', { status: 'waiting', executor: 'here', attention: approval }),
    ],
    chats: { nonblocking: { status: 'waiting', foldedSeq: 7, timeline: [
      { kind: 'decision', pending: true, decisionKind: 'question', request: { openremote_nonblocking_question: true } },
    ] } },
    mode: 'cloud',
    thisDevice: 'here',
    archived: new Set(['archived']),
    devices: [{ id: 'away', online: false }],
  })
  assert.deepEqual(cards.map(card => [card.id, card.stage, boardActivity(card)]), [
    ['nonblocking', 'in_progress', null], ['archived', 'settled', null],
  ])
})

test('running and unread filters do not compete with one another or with a blocker', () => {
  const ids = ['working', 'idle', 'waiting', 'failed']
  const cards = buildBoardCards({
    sessions: ids.map(status => session(status, { status })),
    seen: Object.fromEntries(ids.map(id => [id, 75])),
  })
  assert.deepEqual(countBoardActivity(cards), { attention: 2, running: 1, unread: 1 })
  assert.deepEqual(filterBoardCards(cards, { activity: 'running' }).map(card => card.id), ['working'])
  assert.deepEqual(filterBoardCards(cards, { activity: 'unread' }).map(card => card.id), ['idle'])
})
