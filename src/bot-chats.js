// Where a bot's conversation lives and which one is open: every decision the
// Bots place makes about chats, with no React and no storage in it.
//
// The rule behind all of it: a person talks to a bot inside Bots. A chat that
// belongs to a bot has one address, `bots/<bot>/<chat>`, and any other way of
// asking for it ends up there.

import { isActive } from './status-words.js'
import { isUnread } from './unread.js'

export const BOTS_VIEW = 'bots'
/// Own machine, in the places record: its device id arrives late or never.
export const OWN_MACHINE = 'local'

// ---- addresses ----

const GROUP = 'group:'
export const groupKey = (id) => GROUP + id
export const isGroupKey = (key) => typeof key === 'string' && key.startsWith(GROUP)
export const groupIdOf = (key) => (isGroupKey(key) ? key.slice(GROUP.length) : null)

export const isBotsView = (view) => view === BOTS_VIEW || (typeof view === 'string' && view.startsWith(BOTS_VIEW + '/'))

const encode = (part) => encodeURIComponent(part).replaceAll('%3A', ':')
const decode = (part) => {
  try {
    return decodeURIComponent(part)
  } catch {
    return part
  }
}

/// `bots`, `bots/<bot>` or `bots/<bot>/<chat>`. A group stands where a bot does.
export function botsView(bot = null, chat = null) {
  if (!bot) return BOTS_VIEW
  return [BOTS_VIEW, encode(bot), ...(chat ? [encode(chat)] : [])].join('/')
}

export function parseBotsView(view) {
  if (!isBotsView(view)) return null
  const [, bot = '', chat = ''] = view.split('/')
  return { bot: decode(bot) || null, chat: bot && chat ? decode(chat) : null }
}

/// The pages of Bots that are not a bot. A bot id never starts with a plus, so
/// a bot called "new" keeps its own address.
const SCREENS = ['new', 'groups', 'templates']
export const screenView = (screen) => `${BOTS_VIEW}/+${screen}`
export const botScreen = (view) => SCREENS.find((screen) => screenView(screen) === view) ?? null

// ---- which bot a chat belongs to ----

const participants = (session) => (Array.isArray(session?.participant_bot_ids) ? session.participant_bot_ids : [])

/// The bot a chat was started with, or null for an ordinary chat.
export const botOf = (session) => session?.bot_id || participants(session)[0] || null

/// The same, for a worker too: one that a bot's chat started belongs to that
/// bot, or it would be the only part of the conversation left outside Bots.
export function ownerBot(session, byId) {
  const walked = new Set()
  for (let at = session; at && !walked.has(at.id); at = byId?.get?.(at.parent?.chat)) {
    const bot = botOf(at)
    if (bot) return bot
    walked.add(at.id)
  }
  return null
}

export const sessionsById = (sessions) => new Map((sessions ?? []).map((session) => [session.id, session]))

/// The address of a chat inside Bots, or null when it is not a bot's chat.
export function botRoute(id, byId) {
  const session = byId?.get?.(id)
  const bot = session ? ownerBot(session, byId) : null
  return bot ? botsView(bot, id) : null
}

const sameMembers = (a, b) => a.length === b.length && a.every((id) => b.includes(id))

/// The row a chat is reached from: its group when one has exactly its bots,
/// its own bot otherwise. A group that was edited or removed since leaves its
/// chats with the bot that led them.
export function conversationKey(session, groups = [], byId = null) {
  const members = participants(session)
  if (members.length > 1) {
    const group = groups.find((each) => sameMembers(each.bot_ids ?? [], members))
    if (group) return groupKey(group.id)
  }
  return ownerBot(session, byId)
}

// ---- who started it ----

const RUN_BRIEFS = new Set(['look_around', 'memory_upkeep'])
// The titles the daemon gave these runs before it kept `started_by`.
const RUN_TITLES = [/^Handoff from @/, /^Webhook: /, /\((interactive|look_around|memory_upkeep)\)$/]

/// A run nobody was there for: a schedule, a handoff or a webhook. The daemon
/// says so in `started_by`; a chat from before that is known by its brief or
/// by the title the daemon gave it.
export function isBackgroundRun(session) {
  if (session?.started_by) return true
  return RUN_BRIEFS.has(session?.brief_mode) || RUN_TITLES.some((title) => title.test(session?.title ?? ''))
}

export function runWord(session) {
  const title = session?.title ?? ''
  if (session?.started_by === 'handoff' || /^Handoff from @/.test(title)) return 'Handoff'
  if (session?.started_by === 'webhook' || /^Webhook: /.test(title)) return 'Webhook'
  return 'Routine'
}

/// The title of a run without the brief the daemon appends to it.
export const runTitle = (session) => (session?.title ?? '').replace(/\s*\((interactive|look_around|memory_upkeep)\)$/, '') || runWord(session)

// ---- a bot's conversations ----

const stamp = (value) => (Number.isFinite(value) ? value : 0)
const lastUsed = (session) => stamp(session.last_prompt_at) || stamp(session.updated_at) || stamp(session.created_at)
const newestFirst = (a, b) => lastUsed(b) - lastUsed(a) || String(a.id).localeCompare(String(b.id))

/// Whether a chat runs on the machine whose bots are listed.
export function onMachine(session, machine, thisDevice) {
  if (!session.executor) return !machine || machine === thisDevice
  // Its own id not known yet: nothing says this chat is elsewhere.
  return machine ? session.executor === machine : !thisDevice || session.executor === thisDevice
}

/// Every step of a history that names a bot's chat, as its address in Bots.
/// Two steps that end up on the same page become one, so Back never stands
/// still. The same object when there was nothing to change.
export function routeHistory(nav, byId) {
  const mapped = nav.history.map((view) => botRoute(view, byId) ?? view)
  if (mapped.every((view, index) => view === nav.history[index])) return nav
  const history = []
  let hIndex = 0
  mapped.forEach((view, index) => {
    if (history.at(-1) !== view) history.push(view)
    if (index <= nav.hIndex) hIndex = history.length - 1
  })
  return { ...nav, history, hIndex }
}

/// Every unarchived chat of one bot or group, split into the conversations a
/// person had and the runs that went on without one. A worker is in neither:
/// it is reached from the chat that started it.
export function conversationsOf(key, { sessions = [], groups = [], archived = new Set() } = {}) {
  const talks = []
  const runs = []
  for (const session of sessions) {
    if (session.parent?.chat || archived.has(session.id) || conversationKey(session, groups) !== key) continue
    ;(isBackgroundRun(session) ? runs : talks).push(session)
  }
  return { talks: talks.sort(newestFirst), runs: runs.sort(newestFirst) }
}

/// The conversation a bot opens on. `place` is what was kept for it: a chat, a
/// fresh start with no message yet, or nothing. Without one it is the newest
/// chat a person had with this bot alone.
export function currentConversation(key, { talks = [] }, place = null) {
  if (place?.fresh) return null
  if (place?.chat) {
    const kept = talks.find((session) => session.id === place.chat)
    if (kept) return kept
  }
  return talks.find((session) => isGroupKey(key) || participants(session).length < 2) ?? null
}

// ---- the list ----

export const STATUS_WORDS = { needs: 'Needs you', working: 'Working', unread: 'Unread', paused: 'Paused' }

/// The one mark a row carries, most important first. `rows` are the bot's
/// chats and its workers as the lists read them (`attention`, `liveStatus`...).
export function botStatus({ rows = [], seen = {}, questions = 0, paused = false } = {}) {
  if (questions > 0 || rows.some((row) => row.attention)) return 'needs'
  if (rows.some((row) => isActive(row.liveStatus ?? row.polledStatus))) return 'working'
  if (rows.some((row) => isUnread(seen, row))) return 'unread'
  return paused ? 'paused' : null
}

/// Pinned first, then the dragged order, then the order they were made in.
/// What a bot is doing never decides where it stands.
export function orderBots(bots = [], { pinned = [], order = [] } = {}) {
  const place = new Map(order.map((id, index) => [id, index]))
  const isPinned = (bot) => pinned.includes(bot.config.id) || bot.preferences?.pinned === true
  const rank = (bot) => place.get(bot.config.id) ?? Infinity
  return bots
    .filter((bot) => bot.config.deleted_at == null)
    .map((bot, index) => ({ bot, index }))
    .sort((a, b) => {
      const pin = Number(isPinned(b.bot)) - Number(isPinned(a.bot))
      if (pin) return pin
      const [left, right] = [rank(a.bot), rank(b.bot)]
      if (left !== right) return left < right ? -1 : 1
      return stamp(a.bot.config.created_at) - stamp(b.bot.config.created_at) || a.index - b.index
    })
    .map(({ bot }) => bot)
}

/// The order after `id` was dropped on `target`, or null when nothing moved.
export function movedOrder(ids, id, target) {
  const from = ids.indexOf(id)
  const to = ids.indexOf(target)
  if (from < 0 || to < 0 || from === to) return null
  const next = ids.filter((each) => each !== id)
  next.splice(to, 0, id)
  return next
}

/// The bot after or before the open one, around the ends.
export function neighbourBot(keys, current, step) {
  if (!keys.length) return null
  const at = keys.indexOf(current)
  if (at < 0) return keys[step > 0 ? 0 : keys.length - 1]
  return keys[(at + step + keys.length) % keys.length]
}

const oneLine = (text) => String(text ?? '')
  .replace(/```[\s\S]*?(```|$)/g, ' ')
  .replace(/[*_`#>]+/g, '')
  .replace(/\[([^\]]*)\]\([^)]*\)/g, '$1')
  .trim().replace(/\s+/g, ' ')
  .slice(0, 160)

/// The newest message of a folded transcript, or of raw log events, as the
/// one line a row shows. The person's own words say so.
export function lastLine(items) {
  for (let at = (items?.length ?? 0) - 1; at >= 0; at -= 1) {
    const item = items[at]
    const message = item.type === 'message.added' ? item.message : item.kind === 'message' || item.kind === 'stream' ? item : null
    // The log says `assistant`, a transcript on screen `agent`.
    const role = message?.role ?? (item.kind === 'stream' ? 'agent' : null)
    if (!['user', 'agent', 'assistant'].includes(role)) continue
    const line = oneLine(message.text)
    if (line) return role === 'user' ? `You: ${line}` : line
  }
  return ''
}

// ---- what this console keeps ----
//
// { [machine]: { last, order: [id], chats: { [key]: { chat } | { fresh } } } }

const PLACES_KEPT = 200
const record = (value) => (value && typeof value === 'object' && !Array.isArray(value) ? value : {})

export function normalizePlaces(raw) {
  const out = {}
  for (const [machine, value] of Object.entries(record(raw))) {
    const chats = {}
    for (const [key, place] of Object.entries(record(record(value).chats)).slice(-PLACES_KEPT)) {
      if (typeof place?.chat === 'string' && place.chat) chats[key] = { chat: place.chat }
      else if (place?.fresh) chats[key] = { fresh: true }
    }
    out[machine] = {
      last: typeof value?.last === 'string' ? value.last : null,
      order: Array.isArray(value?.order) ? value.order.filter((id) => typeof id === 'string') : [],
      chats,
    }
  }
  return out
}

export const placesOf = (places, machine) => places[machine ?? OWN_MACHINE] ?? { last: null, order: [], chats: {} }

export function withPlace(places, machine, patch) {
  const at = placesOf(places, machine)
  const next = { ...at, ...patch, chats: patch.chats ? { ...at.chats, ...patch.chats } : at.chats }
  return { ...places, [machine ?? OWN_MACHINE]: next }
}

/// The bot that shows when Bots is opened with none named: the last one used,
/// or the first of the list when that one is gone.
export const landingBot = (keys, last) => (keys.includes(last) ? last : keys[0] ?? null)
