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
  followChats,
  groupCardsByStage,
  heldStage,
  isValidStage,
  linkBacklogChat,
  loadBoardState,
  moveBacklogCard,
  normalizeBoardState,
  removeBacklogCard,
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
  assert.equal(deriveChatStage({ status: 'waiting', offline: true }), null)
  assert.equal(deriveChatStage({ status: 'working' }), 'in_progress')
  assert.equal(deriveChatStage({ status: 'running' }), 'in_progress')
  assert.equal(deriveChatStage({ status: 'starting' }), 'in_progress')
  assert.equal(deriveChatStage({ status: 'failed' }), 'review')
  assert.equal(deriveChatStage({ status: 'idle' }, { unread: true }), 'review')
  assert.equal(deriveChatStage({ status: 'stopped' }, { unread: true }), 'review')
  assert.equal(deriveChatStage({ status: 'idle' }, { unread: false }), null, 'an idle chat nobody put here is not work')
  assert.equal(deriveChatStage({ status: 'idle' }, { onBoard: true }), 'review')
  // Live status supersedes stale poll status.
  assert.equal(deriveChatStage({ liveStatus: 'running', polledStatus: 'waiting' }), 'in_progress')
})

test('a move by hand holds until the person sends more', () => {
  let state = setChatStageOverride(emptyBoardState(), 'c1', 'settled', 'review', 50)
  assert.equal(heldStage(state, 'c1', 50), 'settled')
  assert.equal(heldStage(state, 'c1', 60), null)
  state = followChats(state, [{ id: 'c1', last_prompt_at: 60 }], [])
  assert.deepEqual([state.overrides, state.moves], [{}, {}])

  // Moving back to where the chat stands ends the move too.
  state = setChatStageOverride(state, 'c1', 'settled', 'review', 60)
  assert.deepEqual(setChatStageOverride(state, 'c1', 'review', 'review', 60).overrides, {})
  assert.deepEqual(clearChatStageOverride(state, 'c1').moves, {})

  // A board saved before moves had a time keeps them, from now on.
  const old = normalizeBoardState({ version: 1, overrides: { c1: 'settled', gone: 'review' }, backlog: [] })
  assert.equal(followChats(old, [], []), old, 'an empty list proves nothing')
  const followed = followChats(old, [{ id: 'c1', last_prompt_at: 60 }], [])
  assert.deepEqual([followed.overrides, followed.moves], [{ c1: 'settled' }, { c1: 60 }])
})

test('a task and its chat are one card, from Pending to settled and back', () => {
  let state = addBacklogCard(emptyBoardState(), { title: 'Fix the parser', prompt: 'Fix it' }, { now: 1, id: 't1' })
  const view = (session, extra = {}) => {
    const sessions = [session, { id: 'other', status: 'idle' }].filter(Boolean)
    const cards = buildBoardCards({ sessions, state, now: 1_000_000, ...extra })
    state = followChats(state, sessions, cards)
    return cards
  }
  assert.deepEqual(view(null).map((c) => [c.id, c.stage]), [['t1', 'pending']])

  state = linkBacklogChat(state, 't1', 'c1', { now: 2 })
  const chat = { id: 'c1', title: 'chat', status: 'working', harness: 'codex', last_prompt_at: 10, updated_at: 10 }
  const [card, ...rest] = view(chat)
  assert.deepEqual([card.kind, card.id, card.chatId, card.title, card.stage, card.busy], ['backlog', 't1', 'c1', 'Fix the parser', 'in_progress', true])
  assert.equal(rest.length, 0, 'the chat has no second card')

  assert.equal(view({ ...chat, status: 'idle' })[0].stage, 'review')
  assert.equal(state.backlog[0].stage, 'review')
  state = setChatStageOverride(state, 'c1', 'settled', 'review', 10)
  assert.equal(view({ ...chat, status: 'idle' })[0].stage, 'settled')
  assert.equal(view({ ...chat, status: 'working', last_prompt_at: 20 })[0].stage, 'in_progress', 'more was sent')

  const archived = view({ ...chat, status: 'idle', last_prompt_at: 20 }, { archived: new Set(['c1']) })[0]
  assert.deepEqual([archived.stage, archived.archived], ['settled', true])
  view({ ...chat, last_prompt_at: 20 })
  const gone = view(null)[0]
  assert.deepEqual([gone.gone, gone.live, gone.stage, gone.chatId], [true, false, 'review', undefined])

  // Another chat takes over, and the first one makes no card of its own.
  state = linkBacklogChat(state, 't1', 'c2', { now: 3 })
  assert.deepEqual(state.backlog[0].pastChats, ['c1'])
  const cards = buildBoardCards({ sessions: [{ ...chat, status: 'idle' }, { id: 'c2', status: 'working' }], archived: new Set(['c1']), state })
  assert.deepEqual(cards.map((c) => c.id), ['t1'])
  assert.deepEqual(normalizeBoardState(JSON.parse(JSON.stringify(state))), state, 'links are saved')
})

test('a chat just started is not called deleted, and one in Cloud is left out of Local', () => {
  const state = linkBacklogChat(addBacklogCard(emptyBoardState(), { title: 'A' }, { now: 1, id: 't1' }), 't1', 'c1', { now: 1000 })
  const [fresh] = buildBoardCards({ sessions: [{ id: 'x', status: 'idle' }], state, now: 2000 })
  assert.deepEqual([fresh.stage, fresh.gone, fresh.chatId], ['in_progress', false, 'c1'])
  const sessions = [{ id: 'c1', status: 'working', executor: 'server' }]
  assert.deepEqual(buildBoardCards({ sessions, state, thisDevice: 'here', mode: 'local' }), [])
  assert.equal(buildBoardCards({ sessions, state, thisDevice: 'here', mode: 'cloud', devices: [{ id: 'server', online: true }] })[0].stage, 'in_progress')
})

test('a chat the board showed stays until it is settled, and an idle one never appears', () => {
  const chat = (status, extra) => [{ id: 'c1', status, ...extra }, { id: 'idle', status: 'idle' }]
  let state = emptyBoardState()
  state = followChats(state, chat('working'), buildBoardCards({ sessions: chat('working'), state }))
  assert.deepEqual(state.shown, ['c1'])
  const cards = buildBoardCards({ sessions: chat('idle'), state })
  assert.deepEqual(cards.map((c) => [c.id, c.stage]), [['c1', 'review']])
  assert.equal(followChats(state, chat('idle'), cards), state, 'nothing new writes nothing')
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

test('a bot\'s card does not name the folder RMA keeps for it', () => {
  const chat = { harness: 'claude_code', status: 'waiting', created_at: 1, updated_at: 2, last_prompt_at: 1 }
  const cards = buildBoardCards({
    sessions: [
      { ...chat, id: 'own', bot_id: 'digest', workspace: '/data/bots/morning-repo-digest' },
      { ...chat, id: 'given', bot_id: 'digest', workspace: '/work/site' },
      { ...chat, id: 'plain', workspace: '/work/loose' },
    ],
    projects: [{ id: 'site', name: 'Site', folders: ['/work/site'] }],
  })
  const label = (id) => cards.find((card) => card.chatId === id)?.projectLabel
  assert.equal(label('own'), null)
  assert.equal(label('given'), 'Site')
  assert.equal(label('plain'), 'loose')
})
