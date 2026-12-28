// Pure rules and daemon client adapters for per-turn shadow snapshots, safe
// working-tree revert, and local chat fork-before-message.
//
// Matches `daemon/crates/openremote-daemon/src/snapshots.rs` 1:1:
//   - GET  /sessions/{id}/snapshots
//   - POST /sessions/{id}/turns/{turn_id}/revert
//   - POST /sessions/{id}/fork
//
// All three routes are console-only on the computer that owns the working tree
// (never in PEER_ROUTES). Because `DaemonApi.call()` flattens non-2xx responses
// into `Error(json.error)`, `revertTurn` uses `api.fetch` directly when present
// so `409 Conflict` payloads (`code: "dirty_since_turn"`, `modified_paths`) are
// preserved verbatim without touching `src/api/daemon.js`.

import { linkAbort, newRequestId } from './api/daemon.js'
import { carryAppDraft } from './app-selection.js'
import { consoleError } from './error-copy.js'
import { seg } from './shape.js'
import { isActive } from './status-words.js'

export const DIRTY_CONFLICT_CODE = 'dirty_since_turn'
export const REVERT_TIMEOUT_MS = 15000

export const REVERT_MODES = [
  {
    id: 'files_only',
    label: 'Revert files only',
    note: 'Restore the repository working tree to its pre-turn snapshot and keep the full chat transcript.',
  },
  {
    id: 'files_and_rewind',
    label: 'Revert files and rewind chat',
    note: 'Restore files to the pre-turn snapshot and rewind this local chat back before that turn.',
  },
]

const VALID_MODES = new Set(REVERT_MODES.map((entry) => entry.id))

export function isValidRevertMode(mode) {
  return typeof mode === 'string' && VALID_MODES.has(mode)
}

export function shortSha(sha) {
  const clean = String(sha ?? '').trim()
  return clean.length > 8 ? clean.slice(0, 8) : clean
}

export function normalizeTurnSnapshot(raw) {
  if (!raw || typeof raw !== 'object') return null
  const turn = Number(raw.turn)
  if (!Number.isInteger(turn) || turn < 0) return null
  const preSha = typeof raw.pre_turn_tree_sha === 'string' ? raw.pre_turn_tree_sha.trim() : ''
  if (!preSha) return null
  return {
    session_id: typeof raw.session_id === 'string' ? raw.session_id : null,
    turn,
    repo_root: typeof raw.repo_root === 'string' ? raw.repo_root : '',
    pre_turn_tree_sha: preSha,
    pre_turn_ref: typeof raw.pre_turn_ref === 'string' ? raw.pre_turn_ref : null,
    post_turn_tree_sha: typeof raw.post_turn_tree_sha === 'string' ? raw.post_turn_tree_sha.trim() : null,
    post_turn_ref: typeof raw.post_turn_ref === 'string' ? raw.post_turn_ref : null,
    created_at: typeof raw.created_at === 'number' && Number.isFinite(raw.created_at) ? raw.created_at : 0,
    completed_at: typeof raw.completed_at === 'number' && Number.isFinite(raw.completed_at) ? raw.completed_at : null,
    turn_start_seq: Number.isInteger(raw.turn_start_seq) ? raw.turn_start_seq : null,
  }
}

/** Sort recorded snapshots newest turn first. */
export function sortTurnSnapshots(list) {
  return (Array.isArray(list) ? list : [])
    .map(normalizeTurnSnapshot)
    .filter(Boolean)
    .sort((a, b) => b.turn - a.turn || b.created_at - a.created_at)
}

/** Whether a chat lives on another Cloud device rather than this computer. */
export function isRemoteChat(chat, thisDevice = null) {
  if (!chat?.executor) return false
  if (!thisDevice) return true
  return chat.executor !== thisDevice
}

/** Whether a chat is currently streaming or waiting mid-turn. */
export function isChatBusy(chat) {
  if (!chat) return false
  return Boolean(chat.running) || isActive(chat.status)
}

/**
 * Guard determining whether a turn snapshot revert is allowed right now.
 * Mirrors daemon rules: console-only on this computer, never while a turn is
 * live, and `files_and_rewind` is refused for synced chats.
 */
export function canRevertTurn(chat, { mode = 'files_only', thisDevice = null, snapshot = null, allowRemote = false } = {}) {
  if (!chat?.id) {
    return { allowed: false, reason: 'Open a chat to revert a recorded turn.' }
  }
  if (!isValidRevertMode(mode)) {
    return { allowed: false, reason: `Unsupported revert mode '${mode}'.` }
  }
  if (!allowRemote && isRemoteChat(chat, thisDevice)) {
    return {
      allowed: false,
      reason: 'Snapshots and file reverts run only on the computer holding the working tree.',
    }
  }
  if (isChatBusy(chat)) {
    return {
      allowed: false,
      reason: 'Wait for the current turn to finish before reverting files.',
    }
  }
  if (!chat.workspace) {
    return {
      allowed: false,
      reason: 'This chat has no project folder, so no git working tree snapshot exists.',
    }
  }
  if (mode === 'files_and_rewind' && Boolean(chat.executor)) {
    return {
      allowed: false,
      reason: 'Rewinding the transcript is only available for local private chats. Choose Revert files only or fork before a message.',
    }
  }
  if (snapshot !== null && !normalizeTurnSnapshot(snapshot)) {
    return {
      allowed: false,
      reason: 'Select a recorded turn snapshot first.',
    }
  }
  return { allowed: true, reason: null }
}

/**
 * Guard determining whether a prompt message can be forked/rewound cleanly.
 * Forking copies strictly preceding messages into a fresh chat without
 * modifying the original transcript.
 */
export function canRewindMessage(chat, message, { thisDevice = null, allowRemote = false } = {}) {
  if (!chat?.id) {
    return { allowed: false, reason: 'No chat is open.' }
  }
  if (chat.shared) {
    return { allowed: false, reason: 'Continue this chat to change what was asked.' }
  }
  if (!message || message.kind !== 'message' || message.role !== 'user' || !message.id) {
    return { allowed: false, reason: 'Only a message you sent can be edited in a new chat.' }
  }
  if (!allowRemote && isRemoteChat(chat, thisDevice)) {
    return {
      allowed: false,
      reason: 'This works on the computer that runs the chat.',
    }
  }
  if (isChatBusy(chat)) {
    return {
      allowed: false,
      reason: 'Available when this reply ends.',
    }
  }
  return { allowed: true, reason: null }
}

/**
 * Extract structured `409 Conflict` (`code: "dirty_since_turn"`) details from
 * either a raw JSON payload or a thrown error carrying the response body.
 */
export function parseDirtyConflict(input) {
  if (!input || typeof input !== 'object') return null
  const body =
    input.body && typeof input.body === 'object'
      ? input.body
      : input.data && typeof input.data === 'object'
        ? input.data
        : input.payload && typeof input.payload === 'object'
          ? input.payload
          : input

  const status = typeof input.status === 'number' ? input.status : typeof body.status === 'number' ? body.status : null
  const code = typeof body.code === 'string' ? body.code : typeof input.code === 'string' ? input.code : null
  const message =
    typeof body.error === 'string'
      ? body.error
      : typeof input.message === 'string'
        ? input.message
        : ''

  const looksDirty =
    code === DIRTY_CONFLICT_CODE ||
    (status === 409 && /working tree changed since this turn finished/i.test(message))

  if (!looksDirty) return null

  const rawPaths = Array.isArray(body.modified_paths)
    ? body.modified_paths
    : Array.isArray(input.modified_paths)
      ? input.modified_paths
      : []

  const modified_paths = [
    ...new Set(rawPaths.filter((p) => typeof p === 'string' && p.trim()).map((p) => p.trim())),
  ].sort()

  return {
    code: DIRTY_CONFLICT_CODE,
    session_id: typeof body.session_id === 'string' ? body.session_id : null,
    turn: Number.isInteger(body.turn) ? body.turn : null,
    expected_tree_sha: typeof body.expected_tree_sha === 'string' ? body.expected_tree_sha : null,
    current_tree_sha: typeof body.current_tree_sha === 'string' ? body.current_tree_sha : null,
    modified_paths,
    message: message || 'The working tree changed after this turn finished.',
  }
}

/**
 * Match a recorded snapshot's turn number to its user prompt snippet when the
 * transcript is loaded in memory (1-based turn index over user messages).
 */
export function promptPreviewForTurn(chat, turn) {
  if (!chat || !Array.isArray(chat.timeline) || !Number.isInteger(turn) || turn < 0) return null
  const prompts = chat.timeline.filter(
    (item) => item?.kind === 'message' && item.role === 'user' && typeof item.text === 'string' && item.text.trim(),
  )
  // Daemon turn counters can be 0-based or 1-based depending on driver history;
  // prefer exact 1-based index when within bounds, falling back to 0-based.
  const entry = prompts[turn - 1] ?? prompts[turn] ?? null
  if (!entry) return null
  const firstLine = entry.text.trim().split('\n')[0].trim()
  return firstLine.length > 72 ? `${firstLine.slice(0, 69)}...` : firstLine
}

/**
 * Build the navigation + composer draft seed returned after `forkBeforeMessage`
 * succeeds, preserving any existing unsaved draft text cleanly.
 */
export function buildRewindSeed({ forkResult, originalPrompt = '', existingDraft = '' } = {}) {
  const session = forkResult?.session ?? null
  const chatId = typeof session?.id === 'string' ? session.id : null
  const prompt = String(originalPrompt ?? '').trim()
  const draft = carryAppDraft(String(existingDraft ?? ''), prompt)
  return {
    chatId,
    sourceSessionId: typeof forkResult?.source_session_id === 'string' ? forkResult.source_session_id : null,
    beforeMessageId: typeof forkResult?.before_message_id === 'string' ? forkResult.before_message_id : null,
    exclusive: forkResult?.exclusive !== false,
    copiedMessages: Number.isInteger(forkResult?.copied_messages) ? forkResult.copied_messages : 0,
    draft,
    session,
  }
}

function makeHttpError(status, message, body = null) {
  const error = new Error(message || `HTTP ${status}`)
  error.status = status
  if (body && typeof body === 'object') error.body = body
  return error
}

/** `GET /sessions/{id}/snapshots` */
export async function listTurnSnapshots(api, sessionId, { signal = null } = {}) {
  if (!sessionId) throw consoleError('A chat id is required to read turn snapshots.')
  if (!api || typeof api.call !== 'function') {
    throw consoleError('The daemon connection is not ready yet.')
  }
  const res = await api.call('GET', `/sessions/${seg(sessionId)}/snapshots`, null, { signal })
  return {
    session_id: res?.session_id ?? sessionId,
    snapshots: sortTurnSnapshots(res?.snapshots),
  }
}

/** What a revert says of the new files it left: the ignore rules it put back
 *  cover them. */
export function leftWords(paths) {
  if (!paths?.length) return ''
  return paths.length === 1
    ? ` ${paths[0]} stayed: it is ignored again.`
    : ` ${paths.length} files stayed, ${paths[0]} among them: they are ignored again.`
}

/**
 * `POST /sessions/{id}/turns/{turn_id}/revert`
 *
 * Returns:
 * - `{ ok: true, conflict: null, result }` on 200 OK
 * - `{ ok: false, conflict, result: null }` on 409 `dirty_since_turn`
 * Throws on network, timeout, or non-conflict HTTP errors.
 */
export async function revertTurn(
  api,
  sessionId,
  turnId,
  { mode = 'files_only', force = false, requestId = null, signal = null, timeoutMs = REVERT_TIMEOUT_MS } = {},
) {
  if (!sessionId) throw consoleError('A chat id is required to revert a turn.')
  const turn = Number(turnId)
  if (!Number.isInteger(turn) || turn < 0) {
    throw consoleError('Choose a valid recorded turn number.')
  }
  if (!isValidRevertMode(mode)) {
    throw consoleError(`Unsupported revert mode '${mode}'.`)
  }
  if (!api) throw consoleError('The daemon connection is not ready yet.')

  const path = `/sessions/${seg(sessionId)}/turns/${seg(String(turn))}/revert`
  const payload = {
    mode,
    force: Boolean(force),
    request_id: requestId ?? newRequestId(),
  }

  // Use the client's transport directly when available so 409 conflict JSON
  // (`code: "dirty_since_turn"`, `modified_paths`) arrives intact.
  if (typeof api.fetch === 'function' && api.url && api.token) {
    const linked = linkAbort({ timeoutMs, signal })
    let response
    let text = ''
    try {
      response = await api.fetch(`${api.url}${api.prefix ?? ''}${path}`, {
        method: 'POST',
        headers: {
          Authorization: `Bearer ${api.token}`,
          'Content-Type': 'application/json',
        },
        body: JSON.stringify(payload),
        signal: linked.signal ?? undefined,
      })
      text = await response.text()
    } catch (err) {
      if (linked.timedOut || err?.name === 'TimeoutError' || err?.name === 'AbortError') {
        if (signal?.aborted) throw err
        const timeoutErr = new Error('The daemon did not answer in time')
        timeoutErr.status = 0
        timeoutErr.code = 'timeout'
        throw timeoutErr
      }
      throw err
    } finally {
      linked.detach()
    }

    let json = null
    try {
      json = text ? JSON.parse(text) : null
    } catch {
      json = null
    }

    if (response.status === 409) {
      const conflict = parseDirtyConflict({ status: 409, ...(json ?? {}) })
      if (conflict) return { ok: false, conflict, result: null }
    }
    if (!response.ok) {
      throw makeHttpError(response.status, json?.error ?? `HTTP ${response.status}`, json)
    }
    if (!json) {
      throw makeHttpError(response.status, 'The daemon answered, but its answer could not be read')
    }
    return { ok: true, conflict: null, result: json }
  }

  if (typeof api.call !== 'function') {
    throw consoleError('The daemon connection is not ready yet.')
  }
  try {
    const res = await api.call('POST', path, payload, { signal, timeoutMs })
    const conflict = parseDirtyConflict(res)
    if (conflict) return { ok: false, conflict, result: null }
    return { ok: true, conflict: null, result: res }
  } catch (err) {
    const conflict = parseDirtyConflict(err)
    if (conflict) return { ok: false, conflict, result: null }
    throw err
  }
}

/** `POST /sessions/{id}/fork` */
export async function forkBeforeMessage(
  api,
  sessionId,
  beforeMessageId,
  { exclusive = true, requestId = null, signal = null } = {},
) {
  if (!sessionId) throw consoleError('A chat id is required to fork a conversation.')
  const target = String(beforeMessageId ?? '').trim()
  if (!target) throw consoleError('Choose a message to fork before.')
  if (!api || typeof api.call !== 'function') {
    throw consoleError('The daemon connection is not ready yet.')
  }
  const res = await api.call(
    'POST',
    `/sessions/${seg(sessionId)}/fork`,
    {
      before_message_id: target,
      exclusive: Boolean(exclusive),
      request_id: requestId ?? newRequestId(),
    },
    { signal },
  )
  return res
}
