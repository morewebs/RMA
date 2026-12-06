import assert from 'node:assert/strict'
import test from 'node:test'
import {
  BOARD_STAGES,
  BOARD_STORAGE_KEY,
  NO_PROJECT_FILTER,
  addBacklogCard,
  adjacentStage,
  boardStartSeed,
  buildBoardCards,
  clearChatStageOverride,
  decodeBoardDrag,
  deriveChatStage,
  emptyBoardState,
  encodeBoardDrag,
  filterBoardCards,
  groupCardsByStage,
  isValidStage,
  loadBoardState,
  moveBacklogCard,
  normalizeBoardState,
  pruneBoardOverrides,
  removeBacklogCard,
  resolveChatStage,
  saveBoardState,
  setChatStageOverride,
  stageMoveFromKey,
  updateBacklogCard,
} from './board.js'

function memoryStorage() {
  const map = new Map()
  return {
    getItem: (key) => (map.has(key) ? map.get(key) : null),
    setItem: (key, value) => map.set(key, String(value)),
    removeItem: (key) => map.delete(key),
  }
}

test('board exposes exactly the four expected stages in order', () => {
  assert.deepEqual(
    BOARD_STAGES.map((s) => [s.id, s.label]),
    [
      ['pending', 'Pending'],
      ['in_progress', 'In progress'],
      ['review', 'Review'],
      ['settled', 'Settled'],
    ],
  )
  assert.equal(isValidStage('review'), true)
  assert.equal(isValidStage('done'), false)
  assert.equal(adjacentStage('pending', -1), null)
  assert.equal(adjacentStage('pending', 1), 'in_progress')
  assert.equal(adjacentStage('review', 1), 'settled')
  assert.equal(adjacentStage('settled', 1), null)
})

test('deriveChatStage maps real chat statuses honestly', () => {
  assert.equal(deriveChatStage({ status: 'working' }, { archived: true }), 'settled')
  assert.equal(deriveChatStage({ status: 'waiting' }), 'review')
  assert.equal(deriveChatStage({ status: 'idle', pendingDecision: true }), 'review')
  assert.equal(deriveChatStage({ status: 'waiting', offline: true }), 'in_progress')
  assert.equal(deriveChatStage({ status: 'working' }), 'in_progress')
  assert.equal(deriveChatStage({ status: 'running' }), 'in_progress')
  assert.equal(deriveChatStage({ status: 'starting' }), 'in_progress')
  assert.equal(deriveChatStage({ status: 'failed' }), 'review')
  assert.equal(deriveChatStage({ status: 'idle' }, { unread: true }), 'review')
  assert.equal(deriveChatStage({ status: 'stopped' }, { unread: true }), 'review')
  assert.equal(deriveChatStage({ status: 'idle' }, { unread: false }), 'in_progress')
  // Live status supersedes stale poll status.
  assert.equal(deriveChatStage({ liveStatus: 'running', polledStatus: 'waiting' }), 'in_progress')
})

test('explicit overrides supersede derived stage and auto-clear when moved back to derived', () => {
  let state = emptyBoardState()
  state = setChatStageOverride(state, 'c1', 'settled', 'in_progress')
  assert.equal(resolveChatStage({ id: 'c1', status: 'running' }, state), 'settled')

  // Moving back to its derived stage drops the override instead of sticking permanently.
  state = setChatStageOverride(state, 'c1', 'in_progress', 'in_progress')
  assert.deepEqual(state.overrides, {})

  state = setChatStageOverride(state, 'c2', 'pending', 'in_progress')
  state = setChatStageOverride(state, 'c3', 'review', 'in_progress')
  state = pruneBoardOverrides(state, ['c2'])
  assert.deepEqual(state.overrides, { c2: 'pending' })
  state = clearChatStageOverride(state, 'c2')
  assert.deepEqual(state.overrides, {})
})

test('backlog CRUD adds, edits, moves, deletes cards and derives title from prompt when omitted', () => {
  let state = emptyBoardState()
  assert.equal(addBacklogCard(state, { title: '   ', prompt: '' }), state)

  state = addBacklogCard(
    state,
    { title: '', prompt: 'Audit API timeouts\nCheck retry budget', harness: 'claude', projectId: 'p1' },
    { now: 100, id: 't1' },
  )
  assert.equal(state.backlog.length, 1)
  assert.equal(state.backlog[0].title, 'Audit API timeouts')
  assert.equal(state.backlog[0].stage, 'pending')

  state = updateBacklogCard(state, 't1', { title: 'Tighten API timeouts' }, { now: 200 })
  assert.equal(state.backlog[0].title, 'Tighten API timeouts')
  assert.equal(state.backlog[0].updatedAt, 200)

  state = moveBacklogCard(state, 't1', 'review', { now: 300 })
  assert.equal(state.backlog[0].stage, 'review')
  assert.equal(moveBacklogCard(state, 't1', 'invalid'), state)

  state = removeBacklogCard(state, 't1')
  assert.deepEqual(state.backlog, [])
})

test('loadBoardState and saveBoardState safely handle corrupt or partial storage', () => {
  const storage = memoryStorage()
  storage.setItem(BOARD_STORAGE_KEY, '{not valid json')
  assert.deepEqual(loadBoardState(storage), emptyBoardState())

  const repaired = normalizeBoardState({
    overrides: { c1: 'review', c2: 'bogus', '': 'pending' },
    backlog: [
      { id: 't1', title: 'Ship patch', prompt: 'details', stage: 'pending', createdAt: 10, updatedAt: 20 },
      { id: 't1', title: 'Duplicate id ignored' },
      { id: '', title: 'Missing id ignored' },
      { id: 't2', title: '   ', prompt: '   ' },
      { id: 't3', title: 'Bad stage repaired', stage: 'nope' },
    ],
  })
  assert.deepEqual(repaired.overrides, { c1: 'review' })
  assert.deepEqual(repaired.backlog.map((c) => [c.id, c.stage]), [
    ['t1', 'pending'],
    ['t3', 'pending'],
  ])

  assert.equal(saveBoardState(repaired, storage), true)
  assert.deepEqual(loadBoardState(storage), repaired)
})

test('buildBoardCards, filterBoardCards, and groupCardsByStage combine live, archived, unread, and backlog cards', () => {
  const projects = [
    { id: 'proj-api', folders: ['/work/api'] },
    { id: 'proj-web', folders: ['/work/web'] },
  ]
  const sessions = [
    { id: 's-run', title: 'Streaming fix', status: 'working', harness: 'codex', workspace: '/work/api', updated_at: 500 },
    { id: 's-wait-old', title: 'Old approval', status: 'waiting', harness: 'claude', workspace: '/work/api', updated_at: 100 },
    { id: 's-wait-new', title: 'New approval', status: 'waiting', harness: 'claude', workspace: '/work/web', updated_at: 300 },
    { id: 's-unread', title: 'Finished report', status: 'idle', harness: 'opencode', workspace: null, updated_at: 400 },
    { id: 's-arch', title: 'Done cleanup', status: 'idle', harness: 'pi', workspace: '/work/web', updated_at: 200 },
  ]
  let state = addBacklogCard(
    emptyBoardState(),
    { title: 'Add keyboard help', prompt: 'Document board shortcuts', projectId: 'proj-web', harness: 'claude' },
    { now: 600, id: 't-new' },
  )
  const cards = buildBoardCards({
    sessions,
    archived: new Set(['s-arch']),
    seen: { 's-unread': 350 },
    projects,
    mode: 'local',
    state,
  })
  const grouped = groupCardsByStage(cards)
  assert.deepEqual(grouped.pending.map((c) => c.id), ['t-new'])
  assert.deepEqual(grouped.in_progress.map((c) => c.id), ['s-run'])
  // Oldest waiting chat comes first in Review, followed by unread.
  assert.deepEqual(grouped.review.map((c) => c.id), ['s-wait-old', 's-wait-new', 's-unread'])
  assert.deepEqual(grouped.settled.map((c) => c.id), ['s-arch'])

  // Project and search filtering.
  assert.deepEqual(
    filterBoardCards(cards, { projectId: 'proj-api' }).map((c) => c.id).sort(),
    ['s-run', 's-wait-old'],
  )
  assert.deepEqual(
    filterBoardCards(cards, { projectId: NO_PROJECT_FILTER }).map((c) => c.id),
    ['s-unread'],
  )
  assert.deepEqual(
    filterBoardCards(cards, { query: 'shortcuts' }).map((c) => c.id),
    ['t-new'],
  )
  assert.deepEqual(
    filterBoardCards(cards, { query: 'OpenCode' }).map((c) => c.id),
    ['s-unread'],
  )
})

test('stageMoveFromKey and drag payload encoding handle valid and invalid inputs', () => {
  assert.equal(stageMoveFromKey('ArrowRight', 'pending', { altKey: true }), 'in_progress')
  assert.equal(stageMoveFromKey('ArrowLeft', 'review', { altKey: true }), 'in_progress')
  assert.equal(stageMoveFromKey(']', 'review'), 'settled')
  assert.equal(stageMoveFromKey('[', 'pending'), null)
  assert.equal(stageMoveFromKey('ArrowRight', 'pending'), null)
  assert.equal(stageMoveFromKey(']', 'pending', { ctrlKey: true }), null)

  assert.deepEqual(decodeBoardDrag(encodeBoardDrag('backlog', 't1')), { kind: 'backlog', id: 't1' })
  assert.equal(decodeBoardDrag('plain text'), null)
  assert.equal(decodeBoardDrag(JSON.stringify({ kind: 'other', id: 'x' })), null)
})

test('boardStartSeed only keeps pickable Apps and resolves registered project folders', () => {
  const seed = boardStartSeed(
    { title: 'Task title', prompt: 'Run full check', workspace: '/work/api', harness: 'codex' },
    {
      harnesses: [{ id: 'codex' }, { id: 'claude' }],
      projects: [{ id: 'p-api', folders: ['/work/api'] }],
    },
  )
  assert.deepEqual(seed, {
    prompt: 'Run full check',
    projectId: 'p-api',
    workspace: '/work/api',
    harness: 'codex',
  })

  const fallback = boardStartSeed(
    { title: 'Just a title', prompt: '', harness: 'not-installed' },
    { harnesses: [{ id: 'claude' }], projects: [] },
  )
  assert.deepEqual(fallback, {
    prompt: 'Just a title',
    projectId: null,
    workspace: null,
    harness: null,
  })
})
