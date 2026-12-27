import assert from 'node:assert/strict'
import test from 'node:test'
import {
  DIRTY_CONFLICT_CODE,
  REVERT_MODES,
  buildRewindSeed,
  canRevertTurn,
  canRewindMessage,
  forkBeforeMessage,
  listTurnSnapshots,
  parseDirtyConflict,
  promptPreviewForTurn,
  leftWords,
  revertTurn,
  shortSha,
  sortTurnSnapshots,
} from './turn-revert.js'

test('REVERT_MODES matches snapshots.rs RevertMode variants and guards enforce streaming/remote/synced rules', () => {
  assert.deepEqual(REVERT_MODES.map((m) => m.id), ['files_only', 'files_and_rewind'])
  assert.equal(shortSha('a1b2c3d4e5f60718293a'), 'a1b2c3d4')

  const localIdle = { id: 'c1', status: 'idle', running: false, workspace: '/repo', executor: null }
  assert.equal(canRevertTurn(localIdle, { mode: 'files_only' }).allowed, true)
  assert.equal(canRevertTurn(localIdle, { mode: 'files_and_rewind' }).allowed, true)

  const streaming = { ...localIdle, status: 'working', running: true }
  assert.equal(canRevertTurn(streaming, { mode: 'files_only' }).allowed, false)
  assert.equal(canRewindMessage(streaming, { kind: 'message', role: 'user', id: 'm1' }).allowed, false)

  const localSynced = { ...localIdle, executor: 'dev-a' }
  assert.equal(canRevertTurn(localSynced, { mode: 'files_only', thisDevice: 'dev-a' }).allowed, true)
  assert.equal(canRevertTurn(localSynced, { mode: 'files_and_rewind', thisDevice: 'dev-a' }).allowed, false)

  const remote = { ...localIdle, executor: 'dev-b' }
  assert.equal(canRevertTurn(remote, { mode: 'files_only', thisDevice: 'dev-a' }).allowed, false)
  assert.equal(canRewindMessage(remote, { kind: 'message', role: 'user', id: 'm1' }, { thisDevice: 'dev-a' }).allowed, false)

  assert.equal(canRewindMessage(localIdle, { kind: 'message', role: 'agent', id: 'm2' }).allowed, false)
  assert.equal(canRewindMessage(localIdle, { kind: 'message', role: 'user', id: 'm1' }).allowed, true)
})

test('parseDirtyConflict extracts dirty_since_turn conflict details from raw payloads and thrown errors', () => {
  assert.equal(parseDirtyConflict({ error: 'unrelated', status: 500 }), null)

  const fromPayload = parseDirtyConflict({
    status: 409,
    code: DIRTY_CONFLICT_CODE,
    session_id: 'chat-1',
    turn: 3,
    expected_tree_sha: '1111111111111111111111111111111111111111',
    current_tree_sha: '2222222222222222222222222222222222222222',
    modified_paths: ['src/b.js', 'src/a.js', 'src/a.js'],
    error: 'working tree changed since this turn finished; pass force: true to overwrite',
  })
  assert.equal(fromPayload.code, 'dirty_since_turn')
  assert.equal(fromPayload.turn, 3)
  assert.deepEqual(fromPayload.modified_paths, ['src/a.js', 'src/b.js'])

  const err = new Error('working tree changed since this turn finished')
  err.status = 409
  err.body = { code: 'dirty_since_turn', modified_paths: ['README.md'] }
  const fromErr = parseDirtyConflict(err)
  assert.deepEqual(fromErr.modified_paths, ['README.md'])
})

test('the result says which new files stayed because they are ignored again', () => {
  assert.equal(leftWords(undefined), '')
  assert.equal(leftWords([]), '')
  assert.equal(leftWords(['.env']), ' .env stayed: it is ignored again.')
  assert.equal(leftWords(['.env', 'node_modules/a.js']), ' 2 files stayed, .env among them: they are ignored again.')
})

test('listTurnSnapshots, revertTurn (200 + 409 dirty_since_turn), and forkBeforeMessage use exact daemon paths', async () => {
  const calls = []
  const fakeFetch = async (url, init) => {
    calls.push({ url, method: init.method, body: init.body ? JSON.parse(init.body) : null, auth: init.headers.Authorization })
    if (url.endsWith('/turns/2/revert') && JSON.parse(init.body).force === false) {
      return {
        ok: false,
        status: 409,
        text: async () =>
          JSON.stringify({
            code: 'dirty_since_turn',
            session_id: 'chat-9',
            turn: 2,
            modified_paths: ['src/app.js', 'package.json'],
            error: 'working tree changed since this turn finished; pass force: true to overwrite',
          }),
      }
    }
    return {
      ok: true,
      status: 200,
      text: async () =>
        JSON.stringify({
          reverted: true,
          mode: 'files_and_rewind',
          session_id: 'chat-9',
          turn: 2,
          pre_turn_tree_sha: 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa',
          restored_paths: ['src/app.js'],
          removed_paths: ['src/temp.js'],
          already_clean: false,
          rewound: true,
          removed_events: 14,
          session: { id: 'chat-9' },
        }),
    }
  }

  const api = {
    url: 'http://127.0.0.1:4100',
    token: 'tok-local',
    prefix: '',
    fetch: fakeFetch,
    call: async (method, path, body) => {
      calls.push({ method, path, body })
      if (path === '/sessions/chat-9/snapshots') {
        return {
          session_id: 'chat-9',
          snapshots: [
            { session_id: 'chat-9', turn: 1, pre_turn_tree_sha: '1111111111', created_at: 100 },
            { session_id: 'chat-9', turn: 2, pre_turn_tree_sha: '2222222222', created_at: 200 },
          ],
        }
      }
      if (path === '/sessions/chat-9/fork') {
        return {
          session: { id: 'chat-fork-1', title: 'Forked chat' },
          source_session_id: 'chat-9',
          before_message_id: 'msg-5',
          exclusive: true,
          copied_messages: 4,
        }
      }
      throw new Error(`unexpected call: ${path}`)
    },
  }

  const listed = await listTurnSnapshots(api, 'chat-9')
  assert.deepEqual(listed.snapshots.map((s) => s.turn), [2, 1])

  // First revert without force hits 409 dirty_since_turn and returns structured conflict.
  const first = await revertTurn(api, 'chat-9', 2, { mode: 'files_and_rewind', force: false, requestId: 'req-1' })
  assert.equal(first.ok, false)
  assert.equal(first.conflict.code, 'dirty_since_turn')
  assert.deepEqual(first.conflict.modified_paths, ['package.json', 'src/app.js'])

  // Armed retry with force: true succeeds.
  const forced = await revertTurn(api, 'chat-9', 2, { mode: 'files_and_rewind', force: true, requestId: 'req-2' })
  assert.equal(forced.ok, true)
  assert.equal(forced.result.rewound, true)
  assert.equal(forced.result.removed_events, 14)

  const forked = await forkBeforeMessage(api, 'chat-9', 'msg-5', { exclusive: true, requestId: 'req-3' })
  assert.equal(forked.session.id, 'chat-fork-1')
  assert.equal(calls.at(-1).path, '/sessions/chat-9/fork')
  assert.deepEqual(calls.at(-1).body, {
    before_message_id: 'msg-5',
    exclusive: true,
    request_id: 'req-3',
  })
})

test('buildRewindSeed preserves existing unsaved composer draft and sortTurnSnapshots/promptPreviewForTurn work cleanly', () => {
  const sorted = sortTurnSnapshots([
    { turn: 1, pre_turn_tree_sha: 'aaa', created_at: 10 },
    { turn: 3, pre_turn_tree_sha: 'ccc', created_at: 30 },
    { turn: 2, pre_turn_tree_sha: 'bbb', created_at: 20 },
    { turn: -1, pre_turn_tree_sha: 'bad' },
  ])
  assert.deepEqual(sorted.map((s) => s.turn), [3, 2, 1])

  const chat = {
    timeline: [
      { kind: 'message', role: 'user', id: 'u1', text: 'First prompt\nsecond line' },
      { kind: 'message', role: 'agent', id: 'a1', text: 'Done' },
      { kind: 'message', role: 'user', id: 'u2', text: 'Second prompt to inspect' },
    ],
  }
  assert.equal(promptPreviewForTurn(chat, 1), 'First prompt')
  assert.equal(promptPreviewForTurn(chat, 2), 'Second prompt to inspect')

  const seed = buildRewindSeed({
    forkResult: { session: { id: 'fork-7' }, source_session_id: 'orig-1', before_message_id: 'u2', copied_messages: 2 },
    originalPrompt: 'Second prompt to inspect',
    existingDraft: 'Keep my note',
  })
  assert.equal(seed.chatId, 'fork-7')
  assert.equal(seed.copiedMessages, 2)
  assert.equal(seed.draft, 'Keep my note\n\nSecond prompt to inspect')
})
