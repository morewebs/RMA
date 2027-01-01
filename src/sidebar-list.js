// Sidebar arrangement is a device-local view preference, not chat metadata.
// A saved ID can be missing from this view (archived or on another device), so
// displaying and reordering a list never prunes those IDs.

import { heldStates } from './projects.js'
import { isAttentionRow } from './needs-you.js'
import { canonical } from './status-words.js'

const PIN_KEY = 'openremote-pinned-chats'
const ORDER_KEY = 'openremote-chat-order'
const SORT_KEY = 'openremote-chat-sort'
const FILTER_KEY = 'openremote-chat-filter'
const STYLE_KEY = 'openremote-sidebar-style'
const validIds = (value) => [...new Set((Array.isArray(value) ? value : []).filter((id) => typeof id === 'string' && id))]

// Five per project: a head, its chats and the next head within one glance; a
// sixth row is where the column starts pushing the next project out of view.
// The flat Chats list is the catch-all, so it pages at fifteen, the number the
// design used before this rule existed.
export const PROJECT_PAGE = 5
export const CHATS_PAGE = 15

/** Pins in shelf order, repaired: strings only, no duplicates. */
export function loadPins() {
  try {
    return validIds(JSON.parse(localStorage.getItem(PIN_KEY) ?? '[]'))
  } catch {
    return []
  }
}

export function storePins(pins) {
  try {
    localStorage.setItem(PIN_KEY, JSON.stringify(validIds(pins)))
  } catch {
    /* storage unavailable: the pins last this run */
  }
}

/**
 * The list after a press on "Pin" or "Unpin": a new pin goes to the front
 * (newest first), an old one leaves, and a press with no id is the same list.
 */
export function togglePin(pins, id) {
  const list = Array.isArray(pins) ? pins : []
  if (typeof id !== 'string' || !id) return list
  return list.includes(id) ? list.filter((x) => x !== id) : [id, ...list]
}

/** The rows among `rows` that a pin names, in pin order; a pin with no row is skipped. */
export function pinnedRows(rows, pins) {
  const byId = new Map((rows ?? []).map((row) => [row.id, row]))
  return (pins ?? []).map((id) => byId.get(id)).filter(Boolean)
}

/** The pinned rows, and every other row in the order it came. */
export function splitPinnedRows(rows, pins) {
  const kept = new Set(pins)
  return { pinned: pinnedRows(rows, pins), regular: rows.filter((row) => !kept.has(row.id)) }
}

/**
 * A bot's chats live in Bots, so Pinned, Projects and Chats leave them out.
 * Needs you and search are given the rows before this. A row's `botId` is the
 * bot it belongs to (`ownerBot` in bot-chats.js), so a worker goes with its lead.
 */
export function withoutBotChats(rows) {
  return (rows ?? []).filter((row) => !row.botId)
}

// ---- the order of a list ----

/** The sorts the menu offers for chats, in its order. */
export const CHAT_SORTS = [
  { id: 'newest', label: 'Newest first' },
  { id: 'recent', label: 'Recent activity' },
  { id: 'name', label: 'Name' },
  { id: 'manual', label: 'Manual order' },
]

const isListKey = (key) => /^(local|cloud):(flat|(?:project|app):.+)$/.test(key)
const createdAt = (row) => row.createdAt || row.updatedAt || 0
const tieBreak = (a, b) => (a.id < b.id ? -1 : Number(a.id > b.id))
const newestFirst = (a, b) => createdAt(b) - createdAt(a) || tieBreak(a, b)

/**
 * When the user last did something in a chat: the last message they sent, or
 * when the chat began. `updatedAt` moves with every event of a turn, so it
 * only stands in for a chat that has neither.
 */
export function promptedAt(row) {
  return row?.lastPromptAt || (row ? createdAt(row) : 0)
}

/**
 * The rows in the order `sort` names; `order` is the list's own arrangement,
 * for Manual. Nothing a chat does by itself is read here, so work in the
 * background cannot move a row.
 */
export function sortChatRows(rows, sort, order) {
  const list = [...(rows ?? [])]
  if (sort === 'name') {
    return list.sort((a, b) =>
      String(a.title ?? '').localeCompare(String(b.title ?? ''), undefined, { numeric: true, sensitivity: 'base' }) || tieBreak(a, b))
  }
  if (sort === 'recent') return list.sort((a, b) => promptedAt(b) - promptedAt(a) || tieBreak(a, b))
  list.sort(newestFirst)
  return sort === 'manual' ? arrangeChatRows(list, order) : list
}

/**
 * Which sort every list uses, and the lists the user has arranged by hand
 * since (`manual`, by list key). Before there was a choice, a list with a saved
 * order was a dragged one, so with nothing stored those lists stay Manual.
 */
export function loadChatSort(orders = {}) {
  try {
    const saved = JSON.parse(localStorage.getItem(SORT_KEY) ?? 'null')
    if (saved && CHAT_SORTS.some(({ id }) => id === saved.sort)) {
      return { sort: saved.sort, manual: validIds(saved.manual).filter(isListKey) }
    }
  } catch { /* A damaged record is no record. */ }
  return { sort: 'newest', manual: Object.keys(orders) }
}

export function storeChatSort(value) {
  try { localStorage.setItem(SORT_KEY, JSON.stringify(value)) } catch { /* Keep this run's sort. */ }
}

/** The sort one list is drawn with. */
export function sortOfList(chatSort, key) {
  return chatSort.manual.includes(key) ? 'manual' : chatSort.sort
}

/** One list becomes Manual, as a drag makes it; the others keep their sort. */
export function arrangeByHand(chatSort, key) {
  return sortOfList(chatSort, key) === 'manual' ? chatSort : { ...chatSort, manual: [...chatSort.manual, key] }
}

/** One list goes back to the sort the others use. */
export function followSort(chatSort, key) {
  return chatSort.manual.includes(key) ? { ...chatSort, manual: chatSort.manual.filter((other) => other !== key) } : chatSort
}

/**
 * The orders to keep when Manual is chosen for every list: a list on screen
 * that was never arranged starts from the order it is seen in, so choosing
 * Manual moves nothing. `shown` maps a list key to the ids it shows now.
 */
export function ordersForManual(orders, shown) {
  const next = { ...orders }
  for (const [key, ids] of Object.entries(shown)) if (!next[key]?.length && ids.length) next[key] = ids
  return next
}

// The old group was written even when the person had never chosen it.
// Only App was an explicit departure from the former default.
export const SIDEBAR_STYLES = [
  { id: 'activity', name: 'Activity' },
  { id: 'project', name: 'Projects' },
  { id: 'app', name: 'Apps' },
]

export function loadSidebarStyle() {
  try {
    const saved = localStorage.getItem(STYLE_KEY)
    if (saved == null && localStorage.getItem('openremote-chat-group') === 'app') return 'app'
    if (SIDEBAR_STYLES.some(({ id }) => id === saved)) return saved
  } catch { /* Storage is optional. */ }
  return 'activity'
}

export function storeSidebarStyle(style) {
  try { localStorage.setItem(STYLE_KEY, style) } catch { /* Keep this window's choice. */ }
}

// Actionable requests always have their own row, even for a bot, a worker or
// a pin. In Activity, live turns likewise leave their usual place until done.
// Only a prompt changes the order, never a stream event.
export function sidebarSections(listed, pins, activity) {
  const available = listed.filter(row => !isAttentionRow(row))
  if (!activity) return { running: [], ...splitPinnedRows(available, pins) }
  const running = []
  const idle = []
  for (const row of available) {
    if (chatMark([row]) === 'running') running.push(row)
    else idle.push(row)
  }
  return { running: sortChatRows(running, 'recent'), ...splitPinnedRows(idle, pins) }
}

export function appSections(rows, nameOf = (app) => app) {
  const byApp = new Map()
  for (const row of rows ?? []) {
    const app = row.harness ?? ''
    if (!byApp.has(app)) byApp.set(app, { app, name: nameOf(app) || 'Other', items: [] })
    byApp.get(app).items.push(row)
  }
  return [...byApp.values()].sort((a, b) =>
    a.name.localeCompare(b.name, undefined, { sensitivity: 'base' }) || (a.app < b.app ? -1 : 1))
}

// ---- which chats a list shows ----

/** The states the menu can filter by, each with the mark its chats wear. */
export const STATUS_FILTERS = [
  { id: 'unread', label: 'Unread', mark: 'unread' },
  { id: 'working', label: 'Working', mark: 'running' },
  { id: 'waiting', label: 'Needs you', mark: 'waiting' },
]

export function normalizeFilter(value) {
  const known = validIds(value?.status)
  return {
    status: STATUS_FILTERS.map(({ id }) => id).filter((id) => known.includes(id)),
    apps: validIds(value?.apps),
    machines: validIds(value?.machines),
  }
}

export function loadChatFilter() {
  try { return normalizeFilter(JSON.parse(localStorage.getItem(FILTER_KEY) ?? 'null')) } catch { return normalizeFilter(null) }
}

export function storeChatFilter(filter) {
  try { localStorage.setItem(FILTER_KEY, JSON.stringify(filter)) } catch { /* Keep this run's filter. */ }
}

/** The filter after a press on one of its choices: `part` is status, apps or machines. */
export function toggleFilter(filter, part, id) {
  const on = filter[part]
  return normalizeFilter({ ...filter, [part]: on.includes(id) ? on.filter((other) => other !== id) : [...on, id] })
}

/** What of the filter counts in this mode: Local has one machine, so none to choose. */
export function filterIn(filter, mode) {
  return mode === 'cloud' || !filter.machines.length ? filter : { ...filter, machines: [] }
}

export function isFiltering(filter) {
  return filter.status.length + filter.apps.length + filter.machines.length > 0
}

const HAS_STATUS = {
  unread: (row, unread) => unread.has(row.id),
  working: (row) => chatMark([row]) === 'running',
  waiting: (row) => chatMark([row]) === 'waiting',
}

/** The ids of the rows a filter asks for: any choice within a part, and every part. */
export function matchingIds(rows, filter, unread = new Set()) {
  const any = (chosen, test) => chosen.length === 0 || chosen.some(test)
  return new Set((rows ?? []).filter((row) =>
    any(filter.status, (id) => HAS_STATUS[id](row, unread))
    && any(filter.apps, (id) => row.harness === id)
    && any(filter.machines, (id) => row.executor === id)).map((row) => row.id))
}

/**
 * The ids a filtered list shows, given what it showed (`held`). A row that
 * stops matching stays until the person changes the filter or goes to another
 * view, so none goes from under the pointer; the chat they opened stays while
 * it is open. A row that starts matching joins only while the list is `still`:
 * no pointer over it and no keyboard in it. `view` names the filter and mode.
 */
export function holdFiltered(held, { view, matches, active = null, still = true }) {
  if (!held || held.view !== view) return { view, active, ids: new Set(matches) }
  const kept = held.active === active ? held.ids
    : new Set([...held.ids].filter((id) => matches.has(id) || id === active))
  const ids = still && [...matches].some((id) => !kept.has(id)) ? new Set([...kept, ...matches]) : kept
  return ids === held.ids ? held : { view, active, ids }
}

/** The filter in words: "Unread, Codex". `nameOf` answers for an App or a machine. */
export function filterLine(filter, nameOf = (_part, id) => id) {
  return [
    ...STATUS_FILTERS.filter(({ id }) => filter.status.includes(id)).map(({ label }) => label),
    ...filter.apps.map((id) => nameOf('apps', id)),
    ...filter.machines.map((id) => nameOf('machines', id)),
  ].join(', ')
}

function normalizeOrders(value) {
  const entries = []
  for (const [key, ids] of Object.entries(value ?? {})) {
    if (!isListKey(key)) continue
    const order = validIds(ids)
    if (order.length) entries.push([key, order])
  }
  return Object.fromEntries(entries)
}

export function loadChatOrders() {
  try { return normalizeOrders(JSON.parse(localStorage.getItem(ORDER_KEY) ?? '{}')) } catch { return {} }
}

export function storeChatOrders(orders) {
  try { localStorage.setItem(ORDER_KEY, JSON.stringify(normalizeOrders(orders))) } catch { /* Keep the in-memory order. */ }
}

// A chat the user has not placed goes first, so a new one is never hidden
// behind "Show N more". Those keep the order they came in.
export function arrangeChatRows(rows, order) {
  if (!order?.length) return rows
  const rank = new Map(order.map((id, i) => [id, i]))
  return [...rows].sort((a, b) => (rank.get(a.id) ?? -1) - (rank.get(b.id) ?? -1))
}

function placeId(ids, id, target, side, insert = false) {
  if (!id || id === target || (target != null && !['before', 'after'].includes(side))) return ids
  const at = ids.indexOf(id)
  if (at < 0 && !insert) return ids
  const next = ids.filter((other) => other !== id)
  const anchor = target == null ? 0 : next.indexOf(target)
  if (anchor < 0) return ids
  const to = anchor + Number(target != null && side === 'after')
  if (to === at) return ids
  next.splice(to, 0, id)
  return next
}

export function placePin(pins, id, target = null, side = 'before') {
  return placeId(pins, id, target, side, true)
}

export function reorderChatRows(order, rows, id, target, side) {
  const displayed = arrangeChatRows(rows, order).map((row) => row.id)
  if (!target || placeId(displayed, id, target, side) === displayed) return order
  const known = new Set(order)
  return placeId([...displayed.filter((chatId) => !known.has(chatId)), ...order], id, target, side)
}

/** Placing a row never changes its project; that is a separate drop target. */
export function chatDropIntent(source, target, searching = false) {
  if (searching || !source?.id || !target?.group || source.id === target.id) return null
  if (target.id != null && !['before', 'after'].includes(target.side)) return null
  if (target.group === 'pinned') return 'pin'
  if (target.group === 'recent' || target.group === 'running' || target.group === 'waiting') return null
  return source.group === target.group && target.id ? 'reorder' : null
}

/**
 * Workers under their leads, among `list`: `top` keeps the rows that stand on
 * their own (in the list's order), `kids` maps a lead's id to its workers,
 * oldest first, and `parents` maps a nested worker to its lead. A worker whose
 * lead is not in the list, or is grouped elsewhere (`groupOf`), stands on its own.
 */
export function nestTeams(list, groupOf = () => null) {
  const here = new Map(list.map((row) => [row.id, row]))
  const kids = new Map()
  const parents = new Map()
  const top = []
  for (const row of list) {
    const lead = here.get(row.parent)
    if (lead && lead !== row && groupOf(lead) === groupOf(row)) {
      const workers = kids.get(row.parent) ?? []
      workers.push(row)
      kids.set(row.parent, workers)
      parents.set(row.id, row.parent)
    } else {
      top.push(row)
    }
  }
  for (const workers of kids.values()) workers.sort((a, b) => a.spawnedAt - b.spawnedAt || tieBreak(a, b))
  return { top, kids, parents }
}

/**
 * One regular list as the sidebar draws it, after splitting out pinned rows.
 * Show the first `page`, or all of them once the person asked for more
 * (`expanded`, for this session); any row `keep` names stays visible wherever
 * it sits. `next` is how many rows are left
 * out, so the "Show N more" line never names a number the press will not show,
 * and `hidden` are those rows, for the line's hint (`moreHint`). `items` is the
 * whole list in the order given.
 */
export function planList(items, { page = PROJECT_PAGE, expanded = false, keep = () => false } = {}) {
  const list = items ?? []
  const limit = expanded ? list.length : Math.max(0, page)
  const shown = list.filter((row, i) => i < limit || keep(row))
  const shownIds = new Set(shown.map((row) => row.id))
  const hidden = list.filter((row) => !shownIds.has(row.id))
  return { items: list, shown, hidden, next: hidden.length }
}

// A pinned chat still belongs to its project or the flat list.
export function relocatedChatsLine(pinned) {
  return pinned ? 'Pinned chats are shown above.' : null
}

/**
 * A rule's run is named after the rule and when it ran ("Failing tests - Dec 24,
 * 6:00 PM"). The two parts of that name, or null for one without them.
 */
export function runTitleParts(title) {
  const at = String(title ?? '').lastIndexOf(' - ')
  return at > 0 ? { head: title.slice(0, at), end: title.slice(at) } : null
}

const MARK_WORDS = { waiting: 'Needs you', failed: 'Failed', unsent: 'Message not sent', held: 'A message waits to be sent', running: 'Working', unread: 'Unread' }

/** A mark in words, for the people who do not see it. */
export function markLabel(mark) {
  return MARK_WORDS[mark] ?? null
}

/**
 * The one mark a row's status slot wears, the most pressing first: it needs the
 * user, it failed, it holds a message that was not sent, it is running, it has
 * something unread. `team` is the row
 * with the workers it leads: a lead speaks for all of them. A copy whose device
 * is away has no status to trust.
 */
export function chatMark(team, unread = false, unsent = false) {
  const here = (team ?? []).filter((row) => row && !row.offline)
  if (here.some(isAttentionRow)) return 'waiting'
  const { failed, running } = heldStates(here)
  if (failed > 0) return 'failed'
  if (unsent) return 'unsent'
  // A turn whose question has just been answered is still a turn.
  if (running > 0 || here.some((row) => canonical(row.status) === 'waiting')) return 'running'
  return unread ? 'unread' : null
}

/**
 * What the rows a "Show N more" line leaves out are up to, as the parts the
 * line draws after its count - `{ kind: 'waiting' | 'failed' | 'running', text }` -
 * or null when there is nothing to say. A long list never hides a chat that
 * needs the user, or a failure, behind its page (ported from br-sidebar
 * b941184's dot on the line, in the words a folded project's head uses).
 */
export function moreHint(rows) {
  const { failed, running } = heldStates(rows)
  const waiting = (rows ?? []).filter(isAttentionRow).length
  const parts = []
  if (waiting > 0) parts.push({ kind: 'waiting', text: `${waiting} waiting` })
  if (failed > 0) parts.push({ kind: 'failed', text: `${failed} failed` })
  if (running > 0) parts.push({ kind: 'running', text: `${running} running` })
  return parts.length ? parts : null
}
