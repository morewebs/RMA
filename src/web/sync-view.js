// What the browser's device view shows, as pure rules.
//
// A browser has no local daemon and no copy of the transcript, so everything
// here comes from the two routes a peer may ask a machine for: the synced-chat
// summary and a range of one synced chat's log. The shapes are the daemon's
// own (`crate::sync::summary` and `crate::sync::range`), and nothing here reads
// a field those routes do not send.

/// What a summary row may say about a chat, beside its place in the log. What
/// it is: its App, title and folder, and who or what started it. And its
/// state: its status, what waits on a person (`attention`, null when nothing
/// does, read at `attention_head`), the plan limit that stopped it (`limit`,
/// null when none did), the lead that started it (`parent`), and
/// the two times the sidebar sorts by, when it was created and when the user
/// last wrote in it.
/// A daemon that sends them keeps every row current on each poll; an older
/// one sends none, and a row then knows only what its log said. A field that
/// was not sent is left out rather than guessed.
export function liveFields(session) {
  const out = {}
  for (const field of ['harness', 'title', 'workspace', 'brief_mode', 'started_by', 'rule_id']) {
    if (typeof session?.[field] === 'string' && session[field]) out[field] = session[field]
  }
  // A row that names its App says everything it knows, so a folder it leaves
  // out is a chat that left its project.
  if (out.harness) out.workspace ??= null
  if (Array.isArray(session?.participant_bot_ids)) out.participant_bot_ids = session.participant_bot_ids
  if (typeof session?.status === 'string' && session.status) out.status = session.status
  if (session?.attention === null || (session?.attention && typeof session.attention === 'object')) {
    out.attention = session.attention
  }
  // Null is an answer here too: no limit stops the chat, or none does any more.
  if (session?.limit === null || (session?.limit && typeof session.limit === 'object')) out.limit = session.limit
  if (Number.isSafeInteger(session?.attention_head)) out.attention_head = session.attention_head
  if (session?.parent && typeof session.parent === 'object') out.parent = session.parent
  if (session?.created_at > 0) out.created_at = session.created_at
  if (session?.last_prompt_at > 0) out.last_prompt_at = session.last_prompt_at
  if (typeof session?.bot_id === 'string' && session.bot_id) out.bot_id = session.bot_id
  return out
}

/// The newest of what several copies of a chat say about the user's last
/// message, as a field to spread, so a copy that is behind never takes a chat
/// back down a list. Empty when none of them says.
export function lastPrompt(...copies) {
  const at = Math.max(0, ...copies.map((copy) => copy?.last_prompt_at || 0))
  return at > 0 ? { last_prompt_at: at } : {}
}

/// One summary row, or null for a payload that is not a summary row.
export function summaryRow(session, titles = {}) {
  if (!session || typeof session !== 'object') return null
  if (typeof session.id !== 'string' || !session.id) return null
  return {
    id: session.id,
    executor: typeof session.executor === 'string' ? session.executor : '',
    head: Number.isFinite(session.head) ? session.head : 0,
    updatedAt: Number.isFinite(session.updated_at) ? session.updated_at : 0,
    // An older daemon sends no title: the chat's name is then in its log (a
    // rename event, or its first message).
    title: typeof titles[session.id] === 'string' ? titles[session.id] : null,
    ...liveFields(session),
  }
}

/// The chats the machine says are synced, newest activity first. Tombstoned
/// chats are deleted and never listed.
export function summaryList(payload, titles = {}) {
  const buried = new Set(
    (Array.isArray(payload?.tombstones) ? payload.tombstones : [])
      .map((stone) => stone?.id)
      .filter((id) => typeof id === 'string'),
  )
  const rows = Array.isArray(payload?.sessions) ? payload.sessions : []
  return rows
    .map((session) => summaryRow(session, titles))
    .filter((row) => row && !buried.has(row.id))
    .sort((a, b) => b.updatedAt - a.updatedAt)
}

/// The line under a row's name: when it last changed. A named row does not
/// repeat where it is synced from; that fact belongs to the page, once. An
/// untitled row keeps its short id so two unreadable rows are still distinct.
export function rowLine(row, formats = {}) {
  if (!row) return ''
  const when = formats.when ? formats.when(row.updatedAt) : ''
  if (formats.id) return when ? `${formats.id} · last changed ${when}` : formats.id
  return when
}

/// The first eight characters of a chat id, the most a person needs to tell
/// two untitled rows apart.
export function shortId(id) {
  return typeof id === 'string' ? id.slice(0, 8) : ''
}

/// The name a row shows. The summary carries no title; a title arrives from
/// the chat's own log, so until then the row says what it honestly is.
export function rowTitle(row, titles = {}) {
  const named = titles?.[row?.id] ?? row?.title
  return typeof named === 'string' && named.trim() ? named.trim() : 'Untitled chat'
}

const CLOCK = new Intl.DateTimeFormat(undefined, { hour: '2-digit', minute: '2-digit' })
const MONTH_DAY = new Intl.DateTimeFormat(undefined, { month: 'short', day: 'numeric' })

/// A row's last-changed time: the clock for today, the date before that.
export function relativeWhen(ms, now = Date.now()) {
  if (!Number.isFinite(ms) || ms <= 0) return ''
  const date = new Date(ms)
  if (Number.isNaN(date.getTime())) return ''
  const today = new Date(now)
  return date.toDateString() === today.toDateString() ? CLOCK.format(date) : MONTH_DAY.format(date)
}

const DAY_GROUPS = ['Today', 'Yesterday', 'Previous 7 days', 'Earlier']

/// The list grouped by the local day a chat last changed, in history order.
/// The input is already newest first; this only buckets it, never reorders it.
export function groupByDay(rows, now = Date.now()) {
  const list = Array.isArray(rows) ? rows : []
  const startOfDay = (ms) => {
    const date = new Date(Number.isFinite(ms) ? ms : 0)
    date.setHours(0, 0, 0, 0)
    return date.getTime()
  }
  const today = startOfDay(now)
  const yesterday = new Date(today)
  yesterday.setDate(yesterday.getDate() - 1)
  const week = new Date(today)
  week.setDate(week.getDate() - 7)
  const buckets = new Map(DAY_GROUPS.map((label) => [label, []]))
  for (const row of list) {
    const at = startOfDay(row?.updatedAt)
    const label =
      at >= today
        ? 'Today'
        : at >= yesterday.getTime()
          ? 'Yesterday'
          : at >= week.getTime()
            ? 'Previous 7 days'
            : 'Earlier'
    buckets.get(label).push(row)
  }
  return DAY_GROUPS.map((label) => ({ label, rows: buckets.get(label) })).filter(
    (group) => group.rows.length > 0,
  )
}

/// Read the first `limit` rows' logs to recover their titles, three at a time.
/// The summary carries no title, and this is the only existing route that does.
/// A failed read leaves the row untitled; a cancelled run stops scheduling new
/// reads and ignores answers already in flight.
export async function hydrateTitles(
  rows,
  read,
  { limit = 12, concurrency = 3, isCancelled = () => false, onTitle = () => {} } = {},
) {
  const queue = (Array.isArray(rows) ? rows : []).slice(0, limit)
  let next = 0
  const worker = async () => {
    while (!isCancelled() && next < queue.length) {
      const row = queue[next]
      next += 1
      try {
        const title = await read(row)
        if (!isCancelled() && typeof title === 'string' && title.trim()) onTitle(row.id, title.trim())
      } catch {
        // A row that cannot name itself stays "Untitled chat" and openable.
      }
    }
  }
  const workers = Array.from({ length: Math.min(concurrency, queue.length) }, worker)
  await Promise.all(workers)
}

/// What the empty list says. The second sentence is the part people need:
/// syncing is the desktop app's command, not something this page can do.
export const EMPTY_SUMMARY =
  'No chats are synced from this computer yet. Open a chat in the desktop app and run its Sync command to bring it here.'

/// The cursor after one page: the highest seq actually folded, never a head
/// that the page did not carry. A range page stops at a byte budget, so a head
/// beyond the events is more to fetch, not a position to jump to. Events that
/// skip numbers (a gap) still move the cursor past them, or every poll would
/// ask for the same gap again.
export function advanceCursor(cursor, page) {
  let next = Number.isFinite(cursor) ? cursor : 0
  const events = Array.isArray(page?.events) ? page.events : []
  for (const event of events) {
    if (Number.isFinite(event?.seq) && event.seq > next) next = event.seq
  }
  return next
}

/// Reads a paired computer's range so that no event is left out. Computers up to
/// RMA 0.6.21 answer from the event after the one asked for, so asking for the
/// next event skipped it for good. This asks one event back until an answer
/// holds that event: only a computer that answers exactly sends it, and from
/// then on it is asked exactly. Asking back every time would not do, because a
/// large event fills a page by itself and nothing after it would ever come.
export function createPairedRange() {
  let exact = false
  return async (read, from) => {
    if (exact || from === 0) return read(from)
    const page = await read(from - 1)
    if (!page?.events?.some((event) => event?.seq < from)) return page
    exact = true
    return read(from)
  }
}

/// Whether the page brought anything at all, so the view can say "catching up"
/// only when there is something to catch.
export function pageSize(page) {
  return Array.isArray(page?.events) ? page.events.length : 0
}

/// The machine's own count of what its copy holds, for the status line.
export function headOf(page) {
  return Number.isFinite(page?.head) ? page.head : null
}

/// What a refused chat request means, in the words the view shows. 410 is the
/// daemon's tombstone: the chat was deleted, here or on another device, and
/// nothing will bring it back. 404 is a chat that is private (a private chat is
/// never handed out) or gone from this machine's keeping.
export function chatRefusal(err) {
  const status = err?.status
  if (status === 410) {
    return { sentence: 'This chat was deleted. It no longer exists on the computer that ran it.', stop: true }
  }
  if (status === 404) {
    return { sentence: 'This chat is private, or the computer no longer keeps it.', stop: true }
  }
  return { sentence: 'The computer did not answer. This page keeps trying while the chat is open.', stop: false }
}

/// The request that sends a prompt. The daemon's receipt contract needs the
/// request id, and the console already makes one per action.
export function promptRequest({ id, text, requestId }) {
  return {
    method: 'POST',
    path: `/sessions/${encodeURIComponent(id)}/prompts`,
    body: { request_id: requestId, text },
  }
}

/// The choices a decision offers: the harness's own options, each with the wire
/// id that is posted and the label the person reads.
export function decisionOptions(item) {
  const options = Array.isArray(item?.options) ? item.options : []
  return options.filter((option) => option && (typeof option.id === 'string' || typeof option.id === 'number'))
}

/// The label of the choice a decision was answered with, the way the desktop
/// console names it: the option's own label, never its wire id.
export function answerLabel(item) {
  if (!item) return ''
  const found = decisionOptions(item).find((option) => option.id === item.answeredChoice)
  return found?.label ?? item.answeredChoice ?? ''
}

/// The request that answers a decision, with the same body keys the desktop
/// console sends (`request_id` and `choice`) and no others.
export function answerRequest({ decisionId, choice, requestId }) {
  return {
    method: 'POST',
    path: `/decisions/${encodeURIComponent(decisionId)}/answer`,
    body: { request_id: requestId, choice },
  }
}

/// Whether a decision row can send an answer now. One answer per decision,
/// one request at a time: a pending row that is already answered, already
/// sending, or carrying no choice is not answerable.
export function canAnswerDecision({ pending, answeredChoice, answering, choice } = {}) {
  return Boolean(pending) && answeredChoice == null && !answering && choice != null
}

/// What a refused answer says. The daemon's own sentence when it sent one
/// ("no such decision" is more use than a generic failure), and a plain
/// sentence otherwise; the row stays answerable either way.
export function answerRefusal(err) {
  const said = typeof err?.message === 'string' ? err.message.trim() : ''
  return said || 'The computer refused the answer.'
}

/// Whether the composer has anything worth sending.
export function canSend(text) {
  return typeof text === 'string' && text.trim().length > 0
}

/// A synced summary row as the desktop Session the console's views read. The
/// summary of an older daemon carries only id, executor, head and times; the
/// chat's own log carries the rest: `session.created` and `session.updated` hold the whole Session, and
/// `session.status_changed` moves its status on (with the reason, when it
/// stopped on an error). Events are folded in order onto `base`, the session
/// already read from the log's earlier events, so a row can be brought up to
/// date from the events after the ones it was first read from.
export function syncedSession(row, events = [], base = null) {
  if (!row || typeof row.id !== 'string' || !row.id) return null
  let session = base && typeof base === 'object' ? { ...base } : null
  for (const event of events ?? []) {
    const payload = event?.payload ?? event
    if (payload?.type === 'session.created' || payload?.type === 'session.updated') {
      if (!payload.session || typeof payload.session !== 'object') continue
      // Who started a chat is fixed when it is created: an update from a
      // device that predates teams carries no parent, and must not take the
      // chat out of its team.
      const parent = payload.session.parent ?? session?.parent
      // The limit is left out once it is over.
      session = { ...(session ?? {}), limit: null, ...payload.session }
      if (parent) session.parent = parent
    } else if (payload?.type === 'session.status_changed' && typeof payload.status === 'string') {
      session = { ...(session ?? {}), status: payload.status, last_error: payload.reason ?? null }
    }
  }
  const stamp = (value) => (Number.isFinite(value) ? value : 0)
  return {
    ...(session ?? {}),
    id: row.id,
    executor: row.executor ?? session?.executor ?? null,
    status: session?.status ?? 'idle',
    updated_at: Math.max(stamp(session?.updated_at), stamp(row.updatedAt ?? row.updated_at)),
    head: Number.isFinite(row.head) ? row.head : (session?.head ?? 0),
    harness: session?.harness ?? null,
    workspace: session?.workspace ?? null,
    title: session?.title ?? null,
    limit: session?.limit ?? null,
    ...liveFields(row),
    ...lastPrompt(session, row),
  }
}

/// A row already read from its log, after another summary poll: the head and
/// the time move on, and whatever the summary says about the chat's state
/// replaces what the row had. What only the log says (its title, its App,
/// its folder) stays, and time never runs backwards.
export function refreshedSession(cached, row) {
  const stamp = (value) => (Number.isFinite(value) ? value : 0)
  return {
    ...cached,
    head: Number.isFinite(row?.head) ? row.head : cached.head,
    updated_at: Math.max(stamp(cached?.updated_at), stamp(row?.updatedAt)),
    ...liveFields(row),
    ...lastPrompt(cached, row),
  }
}

/// How long a row read again for its status waits before its next read, and
/// how many such reads one summary poll makes. Every streamed word moves a
/// busy chat's head, so without both a poll read the whole log tail of every
/// busy chat on the list, every five seconds.
export const STALE_REREAD_MS = 20000
export const STALE_READS_PER_POLL = 3

/// The rows worth reading again: read from their log before (`cached`), with
/// events past the last one folded into them (`folded`, by id), and a summary
/// that does not say their status itself, so the log is the only place it
/// moves. A row an open chat's own poll folds (`watched`) is left to it, and
/// a row read within `everyMs` (`readAt`, by id) waits, whatever that read
/// brought. Newest activity first, at most `limit`, so a long list catches up
/// a few rows a poll instead of reading every log at once.
export function staleSummaryRows(rows, {
  folded = new Map(),
  cached = () => false,
  watched = () => false,
  readAt = new Map(),
  now = Date.now(),
  everyMs = STALE_REREAD_MS,
  limit = STALE_READS_PER_POLL,
} = {}) {
  return (Array.isArray(rows) ? rows : [])
    .filter((row) => row?.executor && row.status === undefined && cached(row) && !watched(row))
    .filter((row) => Number.isFinite(row.head) && row.head - 1 > (folded.get(row.id) ?? -1))
    .filter((row) => !(now - (readAt.get(row.id) ?? Number.NEGATIVE_INFINITY) < everyMs))
    .sort((a, b) => (b.updatedAt ?? 0) - (a.updatedAt ?? 0))
    .slice(0, limit)
}

/// A page of a row's log folded into the row: only the events past `folded`,
/// the last one it took. Returns the row and where its fold now stands, or
/// null when the page brings nothing new, or when its new events do not
/// follow on from `folded`: a status change in the gap would be lost, so the
/// row waits for a read from where it stopped.
export function foldPage(before, row, events, folded = -1) {
  const fresh = (Array.isArray(events) ? events : []).filter((event) => Number.isFinite(event?.seq) && event.seq > folded)
  if (!fresh.length || fresh[0].seq > folded + 1) return null
  return { session: syncedSession(row, fresh, before), folded: advanceCursor(folded, { events: fresh }) }
}

/// How long a round of asking every computer waits for the slow ones.
export const SUMMARY_GRACE_MS = 2500

/// Asks every computer for its chats without letting one that does not answer
/// hold up the others. A round waits a moment for all of them, then goes on
/// with what it has: a computer still being asked, or one that just failed,
/// keeps the rows it sent last. It is not asked again before it answered.
/// Only the very first round waits longer, until some computer has answered
/// or all have failed. Gives one `{ machine, payload, failed }` for each
/// computer heard from so far.
export function createSummarySources({ grace = SUMMARY_GRACE_MS, setTimeout: later = globalThis.setTimeout } = {}) {
  const answers = new Map()
  const asking = new Map()
  const ask = (id, read) => {
    if (asking.has(id)) return
    const settle = (answer) => {
      asking.delete(id)
      answers.set(id, answer)
    }
    asking.set(id, Promise.resolve().then(() => read(id)).then(
      (payload) => settle({ payload, failed: false }),
      () => settle({ payload: answers.get(id)?.payload ?? null, failed: true }),
    ))
  }
  return async (ids, read) => {
    for (const id of answers.keys()) if (!ids.includes(id)) answers.delete(id)
    for (const id of ids) ask(id, read)
    const pending = () => ids.map((id) => asking.get(id)).filter(Boolean)
    await Promise.race([Promise.all(pending()), new Promise((resolve) => { later(resolve, grace) })])
    while (!ids.some((id) => answers.get(id)?.payload) && pending().length) await Promise.race(pending())
    return ids.filter((id) => answers.has(id)).map((id) => ({ machine: id, ...answers.get(id) }))
  }
}

/// The machine summaries merged into one list of chats, newest first. A chat
/// can have a copy on every device that holds it; the row with the newest
/// stamp wins, and a tombstone removes the chat everywhere.
export function mergeSyncedSummaries(machines = []) {
  const byId = new Map()
  const buried = new Set()
  for (const { machine, payload } of Array.isArray(machines) ? machines : []) {
    for (const stone of Array.isArray(payload?.tombstones) ? payload.tombstones : []) {
      if (typeof stone?.id === 'string') buried.add(stone.id)
    }
    for (const row of Array.isArray(payload?.sessions) ? payload.sessions : []) {
      if (!row || typeof row.id !== 'string' || !row.id) continue
      const updatedAt = Number.isFinite(row.updated_at) ? row.updated_at : 0
      const head = Number.isFinite(row.head) ? row.head : 0
      const existing = byId.get(row.id)
      if (!existing || updatedAt > existing.updatedAt) {
        byId.set(row.id, { id: row.id, executor: row.executor ?? null, head, updatedAt, source: machine ?? null, ...liveFields(row) })
      }
    }
  }
  return [...byId.values()]
    .filter((row) => !buried.has(row.id))
    .sort((a, b) => b.updatedAt - a.updatedAt)
}
