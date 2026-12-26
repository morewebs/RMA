// A chat from another App in the shape ChatView draws. Its history comes in
// pages of RMA's own events; what a page cannot know, the turn numbers and the
// tool a result belongs to, is filled in here once the pages are together.

import { chatFromSession, foldEvents } from './reducer.js'
import { loadStart, resolveStart } from '../new-chat-start.js'
import { carryPermission, startingPermission } from '../last-permission.js'
import { carriedPermissionWord } from '../permission-modes.js'

/** Two pages as one history, in the log's order, each event once. */
export function mergeEvents(previous, incoming) {
  if (!incoming.length) return previous
  const events = new Map(previous.map((event) => [event.seq, event]))
  for (const event of incoming) events.set(event.seq, event)
  return [...events.values()].sort((a, b) => a.seq - b.seq)
}

/** The same events with their turns numbered, the way the daemon numbers its own. */
export function numberTurns(events) {
  const names = new Map()
  let turn = 0
  let open = false
  return events.flatMap((event) => {
    if (event.type === 'turn.completed') {
      if (!open) return []
      open = false
      return [{ ...event, turn: turn++ }]
    }
    if (event.type === 'message.added') {
      if (event.message.role === 'user') open = true
      return [{ ...event, message: { ...event.message, turn: open ? turn : Math.max(0, turn - 1) } }]
    }
    if (event.type !== 'tool.started' && event.type !== 'tool.result') return [event]
    const now = open ? turn : Math.max(0, turn - 1)
    if (event.type === 'tool.started') {
      names.set(event.call_id, { name: event.name, turn: now })
      return [{ ...event, turn: now }]
    }
    // A result whose call is on an older page waits there: it is drawn with it.
    const call = names.get(event.call_id)
    return call ? [{ ...event, ...call }] : []
  })
}

// The App's own mode, or the nearest one it lists that allows no more.
const ownPermission = (app, word) => word && app
  ? carriedPermissionWord(app.permission_modes, word) ?? carryPermission({ chosen: { app: 'log', word, means: word } }, app) ?? word
  : word ?? null

/**
 * What the chat goes on with: its own settings where its log says, then what
 * the person used last. `logged` is null while the log has not said yet, and
 * then the permission is not guessed.
 */
export function outsideSettings(row, logged, app, { start = loadStart(), setups = [], permission = startingPermission } = {}) {
  const last = resolveStart({ start, setups })
  const used = last.harness === row.app ? last : null
  return {
    model: logged?.model ?? used?.model ?? null,
    effort: logged?.effort ?? (logged?.model ? null : used?.effort ?? null),
    permissionMode: ownPermission(app, logged?.permission_mode) ?? (logged && app ? permission(app) : null),
    fast: false,
  }
}

/** The settings of the RMA chat a first try has made already, in the same shape. */
export const madeSettings = (session) => ({
  model: session.model ?? null, effort: session.effort ?? null, permissionMode: session.permission_mode ?? null, fast: Boolean(session.fast),
})

/** What stands on the permission control while nobody can say which it is. */
export const permissionNote = (known, settings) =>
  settings.permissionMode || known === 'ready' ? null : known === 'failed' ? 'Choose permission' : 'Reading…'

/** The row and what was read of it as one chat. `events` is null until the first page is in. */
export function outsideChat(row, events, settings, note = null) {
  const chat = chatFromSession({
    id: 'native-' + row.id, harness: row.app, title: row.title, workspace: row.cwd, status: 'idle',
    model: settings.model, effort: settings.effort, fast: settings.fast, permission_mode: settings.permissionMode,
    updated_at: row.updated_at,
  })
  chat.permissionNote = note
  if (!events) return chat
  foldEvents(chat, numberTurns(events))
  // A log with nothing to show has been read all the same.
  chat.foldedSeq ??= 0
  chat.title = row.title
  return chat
}

/**
 * Where in the App's log the message Search found is, when it is not among the
 * events read so far. The daemon names a message by its record.
 */
export function recordOf(message, events) {
  const [, offset] = /^native-(\d+)-\d+$/.exec(message ?? '') ?? []
  if (offset == null || events?.some((event) => event.message?.id === message)) return null
  return offset
}

const APPS = { claude: 'Claude', codex: 'Codex' }

/**
 * What stands over the chat: `{ words, action, quiet }`, or null when there is
 * nothing to say. `action` is 'copy' or 'again'.
 */
export function outsideNotice(row, state, { failed = null, unsure = false } = {}) {
  const app = APPS[row.app] ?? 'the original App'
  if (row.conflict) {
    return { words: `There are two different copies of this chat on this computer. Open it in ${app} to choose one, then try again.`, action: 'again' }
  }
  if (failed === 'missing') return { words: 'This chat is no longer on this computer.', action: 'again' }
  if (failed) return { words: 'RMA could not read this chat just now.', action: 'again' }
  if (row.archived) return { words: `This chat is archived in ${app}. Unarchive it there to continue it here.`, action: 'again' }
  if (!state) return null
  if (!state.folder) return { words: `The folder this chat worked in is gone. Put it back to continue here.`, action: 'again' }
  if (state.open === 'elsewhere') {
    const place = state.place ? `Open in ${state.place}` : 'Another App is writing in this chat'
    return { words: `${place}${state.place && state.busy ? ' and working' : ''}. New messages show here. Close it there to continue in RMA.`, action: 'copy' }
  }
  if (unsure) return { words: 'RMA could not read which permission this chat last ran with. Try again, or choose one below.', action: 'again' }
  if (state.open === 'unknown') return { words: 'RMA can’t tell whether this chat is still open in another App.', quiet: true }
  return null
}

/** Whether a message can go into the chat's own conversation, as far as is known now. */
export const canContinue = (row, state) => !row.conflict && !row.archived && state?.folder !== false

/**
 * The daemon's API for the parts of ChatView that ask about the chat by its id.
 * It is no RMA chat yet: there is nothing to read, and a change makes it one.
 */
export function outsideApi(api, chatId, { native, adopt }) {
  const own = Object.create(api)
  own.call = async (method, path, ...rest) => {
    if (!path.includes(chatId)) return api.call(method, path, ...rest)
    if (method === 'GET') throw Object.assign(new Error('This chat has not started in RMA yet.'), { status: 404 })
    const session = await adopt()
    return api.call(method, path.replaceAll(chatId, session.id), ...rest)
  }
  own.blob = async (name, options) => {
    const [, offset, number] = /^native-(\d+)-(\d+)$/.exec(name) ?? []
    return offset == null ? api.blob(name, options) : nativePicture(api, native, offset, number)
  }
  return own
}

async function nativePicture(api, native, offset, number) {
  const response = await api.fetch(`${api.url}${api.prefix}/native-chats/${native}/pictures/${offset}/${number}`, {
    headers: { Authorization: `Bearer ${api.token}` },
  })
  if (!response.ok) throw Object.assign(new Error(`HTTP ${response.status}`), { status: response.status })
  return response.blob()
}

/** The chat was sent to once before, and only its message failed. */
export const alreadyRunning = (err) => /already running/i.test(err?.message ?? '')

export const readState = (api, id, options) => api.call('GET', `/native-chats/${encodeURIComponent(id)}/state`, undefined, options)

/** What the chat last ran with. A setting that is missing is one its log never says. */
export const readSettings = (api, id, options) =>
  api.call('GET', `/native-chats/${encodeURIComponent(id)}/settings`, undefined, { ...options, timeoutMs: 60_000 })

const FIELDS = { permissionMode: 'permission_mode' }

/**
 * Makes the chat one of RMA's, stopped, or a copy of it. `picked` holds what
 * the person chose here; the daemon reads the App's log again for the rest.
 */
export const continueChat = (api, id, settings, { copy = false, picked = {} } = {}) =>
  api.call('POST', `/native-chats/${encodeURIComponent(id)}/continue`, {
    copy, model: settings.model, effort: settings.effort, permission_mode: settings.permissionMode, fast: settings.fast,
    picked: Object.keys(picked).map((key) => FIELDS[key] ?? key),
  }, { timeoutMs: 120_000 })
