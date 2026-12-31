// The daemon API client. Every mutating call carries a client request_id
// (the receipt contract: retries dedup; crashes surface as unknown, never
// resent). SSE subscriptions resume from a cursor. Every call but the
// installer, a plugin install and the event stream carries a timeout, so
// a daemon that is wedged (alive, but not answering) surfaces as an error
// instead of a hang.

import { seg } from '../shape.js'
import { rememberHarnessIcons } from '../harness-icons.js'
import { TOO_LONG_SENTENCE } from '../send-bound.js'
import { STILL_WORKING, consoleError } from '../error-copy.js'

const TOKEN_KEY = 'openremote-daemon-token'
const URL_KEY = 'openremote-daemon-url'

// A normal request must answer within this; a daemon that is alive but
// stuck holds every spinner forever without it. The installer is exempt
// (it runs minutes by design), a plugin install is exempt for the same
// reason (a marketplace entry can be made by running a command), and so
// is the SSE reader (its lifetime is the stream).
const CALL_TIMEOUT_MS = 10000

// Calls whose wait includes a harness boot: creating or resuming a chat
// spawns the harness CLI and waits for its first answer (opencode's serve
// line is capped at 30 s, pi's first RPC at 60 s, claude's model handshake
// at 30 s), so the normal budget would cut a slow cold boot in half and
// a retry would land as a second chat. Well above every daemon-side boot
// cap, still bounded: the poll's own banner (three missed 10 s beats)
// says "not answering" long before this fires.
const BOOT_TIMEOUT_MS = 120000

// The installer waits: a harness install can run for minutes by design, and the
// daemon holds its own limit (ten minutes). This client had no bound at all on it,
// so a daemon that was alive but wedged left the install spinner going with no way
// out but a cancel that not every caller passes. Same ceiling, one second of slack.
const INSTALL_TIMEOUT_MS = 601000

// A message carrying pictures (tens of megabytes at most, as base64), or a
// picture coming back from another device over Cloud: more than a plain
// call's budget, still bounded.
const UPLOAD_TIMEOUT_MS = 60000

// How much of a kept file is asked for at once: half of what another device
// may answer with, so a part always fits.
export const BLOB_PART = 8 * 1024 * 1024

// The daemon gives a page five seconds and its picture five more.
const LINK_TIMEOUT_MS = 15000

// A stop waits for the chat's last words to land: the daemon bounds that
// by its drain (10 s) plus the driver's shutdown (5 s), and a lead's stop
// then waits for its branch the same way, as does a team stop for the
// members under its roots. The normal budget cut that short, so a stop that
// succeeded read as one that did not answer. Above the daemon's worst case
// and above the 30 s a request to another device is given, so whichever
// daemon is slow answers for itself before this gives up.
const STOP_TIMEOUT_MS = 35000

/// What a 413 means when the message carried pictures. This daemon takes
/// 72 MiB on the message routes, far over ten 5 MB pictures, so the refusal
/// is the 4 MiB a request may carry to another device (`/devices/{id}`, or a
/// synced chat that runs elsewhere), not the 2 MB text bound.
export const PICTURES_TOO_LARGE =
  'These pictures are too large to send to a chat on another device - Cloud carries about 4 MB in one message. Send fewer or smaller pictures'

/// What a 413 means for a picture coming back from another device: the
/// answer is past the 16 MiB a device sends back over Cloud.
export const PICTURE_TOO_LARGE_TO_FETCH = 'This picture is too large to bring over from the device that keeps it'

/// The failure of a request that never answered, as one object with the fields the
/// rest of this file's errors carry: `status` 0 (nothing came back) and a `code` the
/// copy can key on. Thrown as a bare Error before this, so a caller that branches on
/// `err.status` to decide "retryable?" or "the daemon's refusal?" saw `undefined`
/// for the one failure the console wrote itself.
function timedOut() {
  const error = new Error('The daemon did not answer in time')
  error.status = 0
  error.code = 'timeout'
  return error
}

/// Whether a failed mutation's outcome is unknown: no answer came back (a
/// timeout, a dropped connection), so the daemon may have done it or not. A
/// status is an answer, and so is the console's own refusal before sending,
/// with two exceptions: 502 and 504 are what a daemon answers when the
/// device it passed the request to did not answer in time, so that device
/// may have done it. 503 is a device that was offline, which did nothing.
export function outcomeUnknown(err) {
  if (err == null || err.voice === 'console') return false
  if (err.status === 502 || err.status === 504) return true
  return !(typeof err.status === 'number' && err.status > 0)
}

// A mutation still `accepted` when the console stopped asking is thrown with
// this code (error-copy.js keeps it, since it writes the sentence).
export { STILL_WORKING }

// A receipt for this request that says the daemon took it and is still on
// it: the answer to a repeated request id whose first run has not finished.
function pendingReceipt(answer, requestId) {
  return Boolean(answer) && typeof answer === 'object' && answer.request_id === requestId && answer.status === 'accepted'
}

// How often, and how far apart, the console asks for the receipt of a
// mutation whose answer never came back. The answer and the timeout can
// cross, so one ask is not enough; a few seconds in all is.
const RECEIPT_TRIES = 3
const RECEIPT_DELAY_MS = 1000
// A receipt is one read from memory. A daemon that cannot answer it quickly
// is the wedged daemon the mutation already timed out on, and the person has
// waited once: a full call budget per ask would double that wait.
const RECEIPT_TIMEOUT_MS = 3000
// The App may finish its sign-in before it answers the address it is given.
const FEED_TIMEOUT_MS = 30000

/// A chat create's answer: the session itself, or, when the daemon answered
/// a repeated request id from its receipt, the session that receipt keeps.
export function createdSession(answer) {
  if (answer && typeof answer === 'object' && typeof answer.request_id === 'string'
    && answer.status === 'completed' && answer.result && typeof answer.result === 'object') {
    return answer.result
  }
  return answer
}

// Calls that leave this machine: a cloud sign-out, a device kind change or
// removal (the registry, over the network), and an enrolment mint. They are
// not the installer, but they are network-shaped and can outlive the ten
// seconds a local read deserves. Bounded, never unlimited: a leave that lands
// after the client has given up reads as a failure, and the retry then
// answers 404, so a person believes they are still signed in when they are
// not.
const CLOUD_TIMEOUT_MS = 60000

// The resume cursor of an SSE stream: the highest event seq the client
// already holds. Only a non-negative integer counts (a digit string too,
// since a cursor can survive a round trip through storage or a URL) -
// anything else is "no cursor", one deliberate full replay, so a garbage
// value can never pose as a position and starve the stream of events.
export function parseCursor(value) {
  if (typeof value === 'number') return Number.isInteger(value) && value >= 0 ? value : null
  if (typeof value === 'string' && /^\d+$/.test(value)) return Number(value)
  return null
}

// One SSE frame, as the protocol defines it: the lines up to the blank line
// that ends it. `id` carries the frame's seq (the daemon writes it first, so
// even a frame whose data cannot be parsed has its position in hand) and
// `data` carries JSON, which the protocol allows to arrive as several lines
// joined by a newline before parsing. A line is `field: value` with one
// optional space after the colon, and a trailing carriage return belongs to
// the line ending, not the payload - both are things a hand-written sender
// does, and either one silently emptied a chat when the reader took a frame
// to be one `data: ` line. Returns `{ seq }` for a frame with an id and no
// data, `{ seq, event }` for a well-formed one, `{ seq, malformed: true }`
// for data that is not JSON, and null for a frame that carries nothing this
// reader can use (a separator or a keep-alive).
export function parseSseFrame(lines) {
  let seq = null
  const data = []
  for (const raw of String(lines ?? '').split('\n')) {
    const line = raw.replace(/\r$/, '')
    // A frame separator, a keep-alive comment (`: ping`), or a line with no
    // field: none of them is a field this reader reads.
    const colon = line.indexOf(':')
    if (colon <= 0) continue
    const field = line.slice(0, colon)
    const value = line.slice(colon + 1).replace(/^ /, '')
    if (field === 'id') {
      const parsed = parseCursor(value)
      if (parsed != null) seq = parsed
    } else if (field === 'data') {
      data.push(value)
    }
  }
  if (!data.length) return seq == null ? null : { seq }
  try {
    return { seq, event: JSON.parse(data.join('\n')) }
  } catch {
    return { seq, malformed: true }
  }
}

// Reads one chat's frames: hands each event on and keeps the place to resume
// from. A garbage `after` is deliberately no place: one clean full replay
// rather than a resume that can never find its position.
export function chatFrames(id, after, onEvent) {
  let cursor = parseCursor(after)
  let skipped = 0
  return {
    cursor: () => cursor,
    read: (text) => {
      const parsed = parseSseFrame(text)
      if (!parsed) return
      if (parsed.event) {
        // A read frame ends the run of skips: the next unreadable frame
        // is a new hole and gets its own note.
        skipped = 0
        // The event's own seq when it carries a sane one; the frame's
        // id line otherwise. Either way the cursor only moves
        // forward to a real position.
        cursor = parseCursor(parsed.event.seq) ?? parsed.seq ?? cursor
        onEvent(parsed.event)
        return
      }
      if (parsed.malformed) {
        // A frame the console cannot read is skipped, not fatal: its
        // seq arrived with the frame, so the cursor still moves past
        // it and a reconnect never replays into the same bad line
        // forever.
        skipped += 1
        if (skipped === 1 || skipped === 10) {
          console.error(`RMA: skipped ${skipped} unreadable event frames in session ${id}`)
        }
        // The transcript hears about the hole once per run: the reducer
        // turns this into one note, so the gap is visible instead of
        // silent.
        if (skipped === 1) onEvent({ type: 'stream_gap' })
        cursor = parsed.seq ?? cursor
      }
      // An id with no data behind it is not a frame: the cursor stays.
    },
  }
}

// Whether a stream close means the session itself is gone: the daemon
// answered 404 ("no such session"), a chat deleted here or on another
// device. No retry can outlive that - every other close (a dropped
// connection, a wedged daemon, another HTTP error) deserves another
// attempt.
export function sessionGone(err) {
  return err?.status === 404
}

// How long a live stream may carry nothing. The daemon writes a keep-alive
// comment every 15 s, so two missed keep-alives is a half-open socket: the
// reader waits on a body that will never speak again, the chat sits frozen
// mid-turn, and the poll meanwhile answers from memory that the session is
// not running. Any chunk counts, a keep-alive included - the point is that
// the wire is alive, not that it carried an event.
export const KEEP_ALIVE_MS = 15000
export const STREAM_IDLE_MS = KEEP_ALIVE_MS * 2 + 5000

// The re-dial interval after a close: quick at first, because a daemon that
// is restarting comes back in a second or two, then doubling to a cap so a
// machine that is asleep or a daemon that keeps dying is not dialed twice a
// second for as long as the chat stays watched. Takes the delay handed out
// last; 0 or absent means the stream just talked, so the ladder restarts.
export const RETRY_BASE_MS = 800
export const RETRY_CAP_MS = 5000

export function nextRetryDelay(previous) {
  if (previous == null || !(previous > 0)) return RETRY_BASE_MS
  return Math.min(previous * 2, RETRY_CAP_MS)
}

export function loadConnection() {
  try {
    return { url: localStorage.getItem(URL_KEY), token: localStorage.getItem(TOKEN_KEY) }
  } catch {
    return { url: null, token: null }
  }
}

export function saveConnection(url, token) {
  try {
    if (url) localStorage.setItem(URL_KEY, url)
    if (token) localStorage.setItem(TOKEN_KEY, token)
  } catch {
    /* storage unavailable */
  }
}

export function clearConnection() {
  try {
    localStorage.removeItem(URL_KEY)
    localStorage.removeItem(TOKEN_KEY)
  } catch {
    /* storage unavailable */
  }
}

export function newRequestId() {
  return globalThis.crypto?.randomUUID?.() ?? `req-${Date.now()}-${Math.random().toString(16).slice(2)}`
}

// Wire one request's fetch signal: the timeout and the caller's own stop
// each abort one controller, and this function owns both listeners so that
// neither outlives the request. The symmetry is the point - a listener left
// behind holds the whole call alive until its signal eventually fires - so
// it is its own function, exported and tested against a fake pair of
// signals instead of a real timer.
//
// `timeoutSignal` is injectable for that test; production never passes it,
// and the budget remains the only way a timeout is made, which is what the
// request-budget test watches.
export function linkAbort({ timeoutMs = null, signal = null, timeoutSignal = null } = {}) {
  const controller = new AbortController()
  let timedOut = false
  const onTimeout = () => {
    timedOut = true
    controller.abort()
  }
  const timer = timeoutSignal ?? (timeoutMs == null ? null : AbortSignal.timeout(timeoutMs))
  if (timer != null) {
    if (timer.aborted) onTimeout()
    else timer.addEventListener('abort', onTimeout, { once: true })
  }
  const forward = signal == null ? null : () => controller.abort()
  if (signal != null) {
    if (signal.aborted) controller.abort()
    else signal.addEventListener('abort', forward, { once: true })
  }
  return {
    // The signal fetch gets: a browser reads a signal, and a request with
    // neither a budget nor a caller stop asks for none (the installer).
    signal: timer == null && signal == null ? null : controller.signal,
    get timedOut() {
      return timedOut
    },
    // Whatever ended the request, both listeners come off here. One that
    // already fired is off by its own `once`, so this is safe on every path.
    detach() {
      if (timer != null) timer.removeEventListener('abort', onTimeout)
      if (signal != null && forward != null) signal.removeEventListener('abort', forward)
    },
  }
}

// The address the client dials: a trailing slash is not part of it, and a
// manual entry without a scheme is read as http (without one, fetch treats
// the address as a relative path and fails confusingly). One function, so
// the constructor and the comparison below cannot disagree.
export function normaliseUrl(url) {
  let clean = url?.replace(/\/+$/, '') ?? null
  if (clean && !/^https?:\/\//.test(clean)) clean = `http://${clean}`
  return clean
}

/// Whether a status report describes the daemon the console is already
/// pointed at. The shell reports on start, on failure and on a respawn, and
/// a report carrying the same address and token is the same daemon: taking
/// it as a new one would tear down every live stream and replay every
/// transcript to arrive where the console already was.
export function sameDaemon(current, url, token) {
  if (!current?.url) return false
  return current.url === normaliseUrl(url) && current.token === token
}

// Navigation consumes these lists in the shell itself. Reject a bad reply so
// the boot/poll code treats it as a failed read and keeps the last good list.
function navigationList(rows, label) {
  if (!Array.isArray(rows) || rows.some((row) => typeof row?.id !== 'string' || !row.id)) {
    throw new Error(`The background service returned an invalid ${label} list`)
  }
  return rows
}

// A new chat as the daemon is asked for it.
function newChatBody(requestId, {
  harness, workspace, model, effort, permissionMode, fast, endpointId, appAccountId, deviceId, synced,
  botId, participantBotIds, worktree,
}) {
  return {
    request_id: requestId,
    harness,
    workspace,
    ...(model ? { model } : {}),
    ...(effort ? { effort } : {}),
    ...(permissionMode ? { permission_mode: permissionMode } : {}),
    ...(fast ? { fast: true } : {}),
    ...(endpointId ? { endpoint_id: endpointId } : {}),
    ...(appAccountId ? { app_account_id: appAccountId } : {}),
    ...(deviceId ? { device_id: deviceId } : {}),
    ...(synced ? { synced: true } : {}),
    ...(botId ? { bot_id: botId } : {}),
    ...(participantBotIds?.length ? { participant_bot_ids: participantBotIds } : {}),
    // A new git worktree of the folder, on a branch of its own.
    ...(worktree && workspace ? { worktree: true } : {}),
  }
}

export class DaemonApi {
  // `prefix` points every call at another of the user's devices, through
  // this daemon (`/devices/<id>`): the same API, answered over there.
  //
  // `fetchImpl` is the one seam the web console needs: in the desktop the
  // address is a loopback port and the global `fetch` dials it, while in a
  // browser the same requests travel over an end-to-end encrypted link. The
  // client never reaches for the global itself, so every request it makes -
  // the ordinary calls and the live event stream - goes through this field.
  //
  // The default is a forwarder rather than the global itself: it reads
  // `globalThis.fetch` when the request is made, so a page (or a test) that
  // swaps the global between calls keeps working, which is the behaviour the
  // desktop has always had and the suite relies on.
  constructor(url, token, prefix = '', fetchImpl = null) {
    this.url = normaliseUrl(url)
    this.token = token
    this.prefix = prefix
    this.messageBodyLimit = prefix.startsWith('/devices/') ? 4 * 1024 * 1024 : 72 * 1024 * 1024
    this.fetch =
      typeof fetchImpl === 'function' ? fetchImpl : (target, init) => globalThis.fetch(target, init)
    // The pause between receipt asks; a test makes it immediate.
    this.sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
  }

  /** The same client, aimed at another of the user's devices. */
  device(id) {
    return id ? new DaemonApi(this.url, this.token, `/devices/${seg(id)}`, this.fetch) : this
  }

  get ready() {
    return Boolean(this.url && this.token)
  }

  async call(method, path, body, { timeoutMs = CALL_TIMEOUT_MS, signal = null, as = 'json' } = {}) {
    let response
    let text = ''
    // The timeout and the caller's own stop (an unmounting folder
    // picker, say) each end the request, whichever fires first. `linked`
    // owns both listeners and takes them off however the request ends.
    const linked = linkAbort({ timeoutMs, signal })
    try {
      response = await this.fetch(`${this.url}${this.prefix}${path}`, {
        method,
        headers: {
          Authorization: `Bearer ${this.token}`,
          ...(body ? { 'Content-Type': 'application/json' } : {}),
        },
        body: body ? JSON.stringify(body) : undefined,
        // `null` opts out (the calls whose wait is the point); otherwise
        // the request must answer within `timeoutMs`.
        signal: linked.signal ?? undefined,
      })
      text = await response.text()
    } catch (err) {
      // A timed-out request reads as "not answering": the signal aborts
      // both the headers wait and a stalled body read, and callers only
      // have err.message to show - the browser's own "signal timed out"
      // says nothing. A caller's own stop is a deliberate cancel, not a
      // failure: the raw error rides through and the stopper ignores it.
      if (linked.timedOut) {
        throw timedOut()
      }
      if (signal?.aborted) {
        throw err
      }
      if (err?.name === 'TimeoutError' || err?.name === 'AbortError') {
        throw timedOut()
      }
      throw err
    } finally {
      linked.detach()
    }
    let json = null
    let unreadable = false
    try {
      json = text ? JSON.parse(text) : null
    } catch {
      unreadable = true
    }
    if (!response.ok) {
      // A body the daemon refused unread arrives with nothing to read, so name the
      // limit instead of the code: "HTTP 413" tells a person nothing about
      // what to cut.
      if (response.status === 413) {
        const tooLong = new Error(typeof json?.error === 'string' ? json.error : TOO_LONG_SENTENCE)
        tooLong.status = 413
        throw tooLong
      }
      const error = new Error(json?.error ?? `HTTP ${response.status}`)
      error.status = response.status
      // A refusal the caller can act on names itself (`code`) and may carry
      // what it found (a clean over uncommitted work says how much).
      if (json && typeof json === 'object') {
        error.body = json
        if (typeof json.code === 'string') error.code = json.code
      }
      throw error
    }
    // One route answers a document rather than JSON (the third-party
    // notices): same timeout, same abort rules, same error shape, and the
    // caller gets the text it actually reads.
    if (as === 'text') return text
    // A success whose body could not be read is not an empty answer: a proxy that
    // truncates, or a daemon killed mid-body, used to hand the caller `null` where a
    // list was promised, so the pane rendered as empty and said nothing.
    if (unreadable) {
      const error = new Error('The daemon answered, but its answer could not be read')
      error.status = response.status
      throw error
    }
    return json
  }

  health() {
    return this.call('GET', '/healthz')
  }

  // The one route that answers a document rather than JSON: the
  // third-party notices, served as plain text because they are read, not
  // parsed. It rides call() so the timeout, the caller's stop and the
  // error shape are the same ones every other route has.
  notices() {
    return this.call('GET', '/notices', null, { as: 'text' })
  }

  capabilities() {
    return this.call('GET', '/capabilities').then((caps) => {
      rememberHarnessIcons(this.iconSource ?? `${this.url ?? ''}${this.prefix}`, caps?.harnesses, {
        remote: Boolean(this.iconSource || this.prefix),
      })
      return caps
    })
  }

  integrationMode() {
    return this.call('GET', '/integration-mode')
  }

  setIntegrationMode(integration_level) {
    return this.call('PUT', '/integration-mode', { integration_level })
  }

  nativeChats(params = {}, { signal } = {}) {
    const search = new URLSearchParams(Object.entries(params).filter(([, value]) => value != null))
    return this.call('GET', '/native-chats?' + search, undefined, { signal })
  }

  configureNativeChats(ids, enabled) {
    return this.call('PUT', '/native-chats/sources', { ids, enabled })
  }

  // `from` asks for everything from one record on, which can be most of a long chat.
  nativeChatHistory(id, params = {}, { signal } = {}) {
    const search = new URLSearchParams(Object.entries(params).filter(([, value]) => value != null))
    return this.call('GET', '/native-chats/' + encodeURIComponent(id) + '/history?' + search, undefined, { signal, ...(params.from != null && { timeoutMs: 60_000 }) })
  }

  nativeChatStream(callbacks) {
    return this.workspaceStream({ ...callbacks, path: '/native-chats/stream', notifyInitial: true })
  }


  async sessions() {
    return navigationList(await this.call('GET', '/sessions'), 'chat')
  }

  session(id) {
    return this.call('GET', `/sessions/${seg(id)}`)
  }

  // Creating the chat boots the harness (up to 60 s of CLI cold start
  // daemon-side) - the boot budget, not the normal one. A create whose answer
  // never came back is asked about by its request id before it is called
  // failed, and a caller retrying one that stayed unknown passes the same id
  // back (`requestId`), so the daemon answers from its receipt instead of
  // starting a second chat. A create on another device (`deviceId`) keeps
  // its receipt on that device, so this daemon is not asked for it.
  createSession({ requestId = null, ...chat }) {
    const { deviceId, appAccountId } = chat
    const id = requestId ?? newRequestId()
    const asked = this.call(
      'POST',
      appAccountId ? '/sessions/with-app-account' : '/sessions',
      newChatBody(id, chat),
      { timeoutMs: BOOT_TIMEOUT_MS },
    )
    return this.settled(
      id,
      asked,
      (receipt) => (receipt.status === 'completed' && receipt.result?.id ? receipt.result : null),
      { ask: !deviceId },
    ).then(createdSession)
  }

  // What became of a mutating request: the daemon's receipt for its request
  // id, whatever status carries it (200 done, 202 taken, 500 failed), or
  // `{ status: 'unknown' }` when the daemon has no record of the id.
  async receipt(requestId) {
    try {
      return await this.call('GET', `/receipts/${seg(requestId)}`, null, { timeoutMs: RECEIPT_TIMEOUT_MS })
    } catch (err) {
      if (err?.body?.request_id === requestId && typeof err.body.status === 'string') return err.body
      throw err
    }
  }

  // A mutation, settled by its receipt when its own answer never came back.
  // `done` reads a receipt into the answer the caller would have had, or null
  // when the receipt does not say the work was done. A receipt that says it
  // failed is the daemon's refusal; one the daemon has no record of (or that
  // cannot be read either) leaves the original failure standing, with the
  // request id on it, so a retry can send the same id and be answered from
  // the receipt rather than done twice. A definite answer carries no id: a
  // retry of a refusal is a new request.
  //
  // `accepted` is not done: the daemon records it before it starts the work,
  // so a prompt whose delivery stalled reads `accepted` until it lands or
  // fails. The receipt is asked again while it says so, and one still
  // `accepted` when the asks run out is a failure marked STILL_WORKING, with
  // its id kept. A retry whose own answer is that receipt (its first run is
  // still going) is met the same way.
  //
  // `ask: false` skips the receipt route: a request this daemon passed on to
  // the device that runs the chat has its receipt there, and asking here
  // would only hear "unknown" after a wait.
  async settled(requestId, asked, done, { ask = true } = {}) {
    let failure
    try {
      const answer = await asked
      if (!pendingReceipt(answer, requestId)) return answer
      failure = new Error('The daemon took this and has not finished it yet')
      failure.status = 202
      failure.body = answer
    } catch (err) {
      if (!outcomeUnknown(err)) throw err
      failure = err
    }
    let pending = failure.status === 202
    for (let attempt = 0; ask && attempt < RECEIPT_TRIES; attempt += 1) {
      if (attempt > 0 || pending) await this.sleep(RECEIPT_DELAY_MS)
      let receipt
      try {
        receipt = await this.receipt(requestId)
      } catch {
        // A daemon that cannot say is not asked again; the failure stands.
        break
      }
      const answer = receipt ? done(receipt) : null
      if (answer != null) return answer
      if (receipt?.status === 'failed') {
        const refused = new Error(receipt.error || 'The daemon could not do this')
        refused.status = 500
        refused.body = receipt
        throw refused
      }
      pending = receipt?.status === 'accepted'
    }
    failure.requestId = requestId
    if (pending) failure.code = STILL_WORKING
    throw failure
  }

  /** Declarative ACP App configs stored in `<data_dir>/acp-harnesses.json`. */
  listAcpHarnesses() {
    return this.call('GET', '/acp/harnesses')
  }

  /** Replace `<data_dir>/acp-harnesses.json` and reprobe Apps immediately. */
  saveAcpHarnesses(harnesses) {
    return this.call('PUT', '/acp/harnesses', { harnesses })
  }

  /** Redacted daemon diagnostics snapshot (no tokens, keys, paths, or transcripts). */
  diagnostics() {
    return this.call('GET', '/diagnostics')
  }

  /** Write an atomic owner-only backup copy (`state.json.bak`) of daemon state. */
  backupState() {
    return this.call('POST', '/state/backup', {})
  }

  /** Syncs a private chat to the user's other devices (it keeps running here). */
  syncSession(id) {
    return this.call('POST', `/sessions/${seg(id)}/sync`, { request_id: newRequestId() })
  }

  /** Deletes a synced chat on every device. A 404 means the chat is already
   *  gone - a second click, or a delete that landed from another device -
   *  which is the outcome asked for, so it resolves instead of raising an
   *  error over a row that is about to disappear anyway. Every other
   *  answer (a chat that is not synced, a signed-out daemon) stays an
   *  error: those are things the user has to hear. */
  async deleteSession(id) {
    try {
      // The computer it runs on ends its App first.
      return await this.call('DELETE', `/sessions/${seg(id)}`, undefined, { timeoutMs: 50_000 })
    } catch (err) {
      if (err?.status === 404) return null
      throw err
    }
  }

  // Cloud mode: this computer's account and devices.

  cloud() {
    return this.call('GET', '/cloud')
  }

  // The receipt contract covers these too: a retry (or a double-firing
  // mount effect) with the same request_id is one mutation, not two.
  // The daemon's cloud routes read what they know and ignore the rest.

  /** Starts a moreweb sign-in; `open` has the daemon open the browser. */
  cloudSignIn({ open = false } = {}) {
    return this.call('POST', '/cloud/signin', { request_id: newRequestId(), open })
  }

  cloudSignInCancel() {
    return this.call('POST', '/cloud/signin/cancel', { request_id: newRequestId() })
  }

  cloudSignOut() {
    return this.call('POST', '/cloud/signout', { request_id: newRequestId() }, { timeoutMs: CLOUD_TIMEOUT_MS })
  }

  cloudDevices() {
    return this.call('GET', '/cloud/devices')
  }

  setDeviceKind(id, kind) {
    return this.accountCall('POST', `/cloud/devices/${seg(id)}/kind`, { request_id: newRequestId(), kind })
  }

  removeDevice(id) {
    return this.accountCall('DELETE', `/cloud/devices/${seg(id)}?request_id=${encodeURIComponent(newRequestId())}`, null)
  }

  createEnrollment() {
    return this.accountCall('POST', '/cloud/enrollments', { request_id: newRequestId() })
  }

  /** A change to the account, which takes the account's own sign-in. */
  async accountCall(method, path, body) {
    try {
      return await this.call(method, path, body, { timeoutMs: CLOUD_TIMEOUT_MS })
    } catch (error) {
      // The Cloud route returns a JSON error if the account token fails.
      // Daemon authentication fails earlier, with a plain 401 instead.
      if (error?.status === 401 && error.message !== 'HTTP 401') error.code = 'cloud_sign_in_required'
      throw error
    }
  }

  /** The subfolders of `path` (default: home) on the device this aims at.
   *  `signal` is the caller's own stop for a navigation that no longer
   *  matters (the folder picker moved on or unmounted). */
  fsDirs(path, { signal = null } = {}) {
    return this.call('GET', `/fs/dirs${path ? `?path=${encodeURIComponent(path)}` : ''}`, null, { signal })
  }

  // A message's body: its words, the chats it points at with @ (from now on
  // the chat's agent may read them, and only them), and the pictures riding
  // it as `attachments` - `{ kind: 'image', mime, data }` with the bytes in
  // base64 (or a whole data URL). Text may be empty when pictures ride.
  //
  // Limits: this daemon takes 5 MB a picture and 10 a message (it answers
  // 400 in words), and refuses pictures to an app that reads none (409, a
  // sentence naming the app). A chat on another device is reached through
  // `/devices/{id}/{*rest}` (or the synced chat's forward), capped at 4 MiB
  // a request and 16 MiB an answer: a message over that is answered 413 and
  // thrown as PICTURES_TOO_LARGE, never as the text bound's sentence.
  messageBody(text, mentionedChats = [], attachments = [], requestId = null) {
    return {
      request_id: requestId ?? newRequestId(),
      text,
      ...(mentionedChats.length ? { mentioned_chats: mentionedChats } : {}),
      ...(attachments.length ? { attachments } : {}),
    }
  }

  async sendMessage(path, body, timeoutMs) {
    if (new TextEncoder().encode(JSON.stringify(body)).length > this.messageBodyLimit) {
      throw consoleError(`This message, its attachments and references exceed the ${Math.round(this.messageBodyLimit / (1024 * 1024))} MB request limit. Remove an attachment or split the message.`)
    }
    try {
      return await this.call('POST', path, body, { timeoutMs })
    } catch (err) {
      if (body.attachments?.length && err?.status === 413) throw consoleError(PICTURES_TOO_LARGE)
      throw err
    }
  }

  // A prompt whose answer never came back is asked about by its request id:
  // a receipt that says the daemon delivered it is a sent prompt. One that
  // says only that the daemon took it is still on its way, and may yet fail,
  // so it is not called sent. One still unknown keeps its id on the failure,
  // for a retry to pass back as `requestId`, which the daemon answers from
  // its receipt rather than saying it twice. `elsewhere` is a chat another
  // device runs: this daemon passes the prompt on and keeps no receipt of it.
  prompt(id, text, mentionedChats = [], attachments = [], { requestId = null, elsewhere = false } = {}) {
    const body = this.messageBody(text, mentionedChats, attachments, requestId)
    const asked = this.sendMessage(
      `/sessions/${seg(id)}/prompts`,
      body,
      attachments.length ? UPLOAD_TIMEOUT_MS : CALL_TIMEOUT_MS,
    )
    return this.settled(
      body.request_id,
      asked,
      (receipt) => (receipt.status === 'completed' ? receipt : null),
      { ask: !elsewhere },
    )
  }

  // A picture from the daemon's blob store, as a Blob of its own type. The
  // token rides the header, which an <img> can't send - the caller turns it
  // into an object URL. `session` asks through the chat's own route, the one
  // another device answers for a synced chat it runs (aim the client there
  // with device(id) first). A 413 there is the 16 MiB answer cap.
  // `size`, where the caller knows it, fetches a large one in parts that each
  // fit under that cap; `onPart` hears how far along it is, from 0 to 1.
  async blob(sha, { session = null, mime = null, size = null, signal = null, onPart = null } = {}) {
    const path = session ? `/sessions/${seg(session)}/blobs/${seg(sha)}` : `/blobs/${seg(sha)}`
    if (!(size > BLOB_PART)) {
      const bytes = await this.bytes(path, { signal })
      return mime && bytes.type !== mime ? new Blob([bytes], { type: mime }) : bytes
    }
    const parts = []
    let got = 0
    while (got < size) {
      const part = await this.bytes(`${path}?offset=${got}&length=${BLOB_PART}`, { signal })
      if (!part.size) throw new Error('The file ended early')
      parts.push(part)
      got += part.size
      onPart?.(Math.min(got / size, 1))
    }
    return new Blob(parts, { type: mime ?? parts[0].type })
  }

  // The bytes a route answers with, as a Blob; a refusal is thrown in the
  // daemon's own words where it gave some.
  async bytes(path, { signal = null } = {}) {
    const linked = linkAbort({ timeoutMs: UPLOAD_TIMEOUT_MS, signal })
    let response
    let bytes
    let said = null
    try {
      response = await this.fetch(`${this.url}${this.prefix}${path}`, {
        headers: { Authorization: `Bearer ${this.token}` },
        signal: linked.signal ?? undefined,
      })
      if (response.ok) bytes = await response.blob()
      else said = await response.json?.().then((body) => body?.error, () => null)
    } catch (err) {
      if (signal?.aborted) throw err
      if (linked.timedOut || err?.name === 'TimeoutError' || err?.name === 'AbortError') throw timedOut()
      throw err
    } finally {
      linked.detach()
    }
    if (!response.ok) {
      const error = new Error(response.status === 413 ? PICTURE_TOO_LARGE_TO_FETCH : said || `HTTP ${response.status}`)
      error.status = response.status
      throw error
    }
    return bytes
  }

  // A file of a chat's folder, for the preview its link opens.
  sessionFile(id, path, { signal = null } = {}) {
    return this.bytes(`/sessions/${seg(id)}/file?path=${encodeURIComponent(path)}`, { signal })
  }

  // What the page behind a link says it is. The daemon fetches the page, so
  // the console itself never contacts the site. In a chat whose bot has no
  // internet, the daemon asks nobody and answers with the address alone.
  linkPreview(url, chat, { signal = null } = {}) {
    return this.call('GET', `/link-preview?url=${encodeURIComponent(url)}&chat=${encodeURIComponent(chat)}`, null, { signal, timeoutMs: LINK_TIMEOUT_MS })
  }

  // A picture on the web a reply names, fetched by the daemon likewise.
  linkPicture(url, { signal = null } = {}) {
    return this.bytes(`/link-picture?url=${encodeURIComponent(url)}`, { signal })
  }

  // Move a chat into one of its machine's projects, named by id, or out of
  // every project with `projectId` null - never by a folder. A running
  // harness restarts in the new folder: the boot budget, like resume. A
  // chat that runs on another device is forwarded there by the daemon.
  moveChat(id, projectId = null) {
    return this.call(
      'POST',
      `/sessions/${seg(id)}/workspace`,
      { request_id: newRequestId(), project_id: projectId ?? null },
      { timeoutMs: BOOT_TIMEOUT_MS },
    )
  }

  // An older daemon ignores an account it does not know and would go on with
  // the existing sign-in, so naming one has a route only newer daemons answer.
  async switchChatApp(id, expectedHarness, harness, appAccountId = null) {
    const receipt = await this.call('POST', `/sessions/${seg(id)}/app${appAccountId ? '/with-app-account' : ''}`, {
      request_id: newRequestId(),
      expected_harness: expectedHarness,
      harness,
      ...(appAccountId ? { app_account_id: appAccountId } : {}),
    }, { timeoutMs: BOOT_TIMEOUT_MS })
    const chat = receipt?.result
    // A ChatGPT plan account comes back as the chat's connection.
    const onAccount = (chat?.app_account_id ?? null) === appAccountId
      || (appAccountId !== null && chat?.endpoint_id === appAccountId)
    if (chat?.id !== id || chat.harness !== harness || !onAccount) {
      throw new Error('Could not confirm the App switch. Refresh the chat before trying again.')
    }
    return receipt.result
  }

  // ---- limits ----

  /** The limit that stopped a chat, and the Apps it could go on in: `{ limit, apps, always }`. */
  chatLimit(id, { signal = null } = {}) {
    return this.call('GET', `/sessions/${seg(id)}/limit`, null, { signal, timeoutMs: 25_000 })
  }

  /** `action`: "switch" goes on in `app` now, "later" when the limit resets, "cancel" forgets the plan. */
  async goOnAfterLimit(id, action, app = null) {
    const receipt = await this.call('POST', `/sessions/${seg(id)}/limit`, {
      request_id: newRequestId(), action, ...(app ? { app } : {}),
    }, { timeoutMs: BOOT_TIMEOUT_MS })
    return receipt?.result
  }

  /** What is done at a limit by itself: `{ rules, switches }`. */
  limitRules({ signal = null } = {}) {
    return this.call('GET', '/limits/rules', null, { signal })
  }

  // `id` on the rule edits; its absence creates. A header without a value
  // keeps the one this computer has.
  async saveLimitRule(rule) {
    return (await this.call('POST', '/limits/rules', { request_id: newRequestId(), ...rule }))?.result
  }

  /** Sends the rule's request alone: `{ ok, status }` or `{ ok, error }`. */
  async testLimitRule(rule) {
    return (await this.call('POST', '/limits/rules/test', { request_id: newRequestId(), ...rule }, { timeoutMs: 20_000 }))?.result
  }

  removeLimitRule(id) {
    return this.call('DELETE', `/limits/rules/${seg(id)}?request_id=${encodeURIComponent(newRequestId())}`)
  }

  setLimitRuleEnabled(id, enabled) {
    return this.call('POST', `/limits/rules/${seg(id)}/enabled`, { request_id: newRequestId(), enabled })
  }

  /** The App a chat always goes on in when `from` hits a limit. Null: none. */
  setLimitSwitch(from, to) {
    return this.call('PUT', `/limits/switches/${seg(from)}`, { request_id: newRequestId(), to })
  }

  // What the chat goes on with after the reply it is writing: an App, its
  // account, a model there, and that model's connection. Null forgets the pick.
  async setNextApp(id, next) {
    const receipt = await this.call('POST', `/sessions/${seg(id)}/next-app${next?.appAccountId ? '/with-app-account' : ''}`, {
      request_id: newRequestId(),
      ...(next ? { harness: next.harness } : {}),
      ...(next?.endpointId ? { endpoint_id: next.endpointId } : {}),
      ...(next?.model ? { model: next.model } : {}),
      ...(next?.appAccountId ? { app_account_id: next.appAccountId } : {}),
    })
    if (receipt?.result?.id !== id) throw new Error('Could not confirm the change. Refresh the chat before trying again.')
    return receipt.result
  }

  // Rename a chat (the composer's /rename).
  rename(id, title) {
    return this.call('POST', `/sessions/${seg(id)}/title`, { request_id: newRequestId(), title })
  }

  // Have the chat's App write a new title. It may have to start first.
  async regenerateTitle(id) {
    const receipt = await this.call('POST', `/sessions/${seg(id)}/title/generate`, { request_id: newRequestId() }, { timeoutMs: 100_000 })
    return receipt?.result ?? null
  }

  // What a composer's / and @ menus offer: a chat's own, or a harness's in
  // a folder before the chat exists. The first ask in a folder starts the
  // harness briefly to list them - the longer budget.
  commands({ harness, workspace, session } = {}) {
    const query = new URLSearchParams()
    if (session) query.set('session', session)
    else {
      if (harness) query.set('harness', harness)
      if (workspace) query.set('workspace', workspace)
    }
    return this.call('GET', `/commands?${query}`, null, { timeoutMs: 60_000 })
  }

  // The messages of this daemon's chats that hold these words, opened or not.
  // `complete: false` means it is still reading: ask the same again.
  searchMessages(words, { limit = 40, signal = null } = {}) {
    return this.call('GET', `/search?${new URLSearchParams({ q: words, messages: limit })}`, null, { signal })
  }

  // The same for the chats of other Apps that are listed here.
  searchNativeChats(words, { limit = 40, signal = null } = {}) {
    return this.call('GET', `/native-chats/search?${new URLSearchParams({ q: words, limit })}`, null, { signal })
  }

  // @ file suggestions in a chat's workspace, or a named folder.
  files({ workspace, session, q = '' } = {}, { signal = null } = {}) {
    const query = new URLSearchParams({ q })
    if (session) query.set('session', session)
    else if (workspace) query.set('workspace', workspace)
    return this.call('GET', `/files?${query}`, null, { signal })
  }

  // Model, effort, and fast on a live chat. A harness that only accepts the
  // change when the chat starts answers 409 - the composer says so. The
  // permission word is saved for the next prompt without interrupting
  // the current reply.
  updateSettings(id, { model, effort, fast, permissionMode }) {
    return this.call('POST', `/sessions/${seg(id)}/settings`, {
      request_id: newRequestId(),
      ...(model ? { model } : {}),
      ...(effort ? { effort } : {}),
      ...(fast != null ? { fast } : {}),
      ...(permissionMode ? { permission_mode: permissionMode } : {}),
    })
  }

  stop(id) {
    return this.call('POST', `/sessions/${seg(id)}/stop`, { request_id: newRequestId() }, { timeoutMs: STOP_TIMEOUT_MS })
  }

  // Agent teams. What the user lets teams do (this computer's: the daemon
  // that runs a lead holds them), and a change to it - `{name: value}`, a
  // null putting a setting back to its default.
  agentSettings() {
    return this.call('GET', '/agents/settings')
  }

  setAgentSettings(patch) {
    return this.call('POST', '/agents/settings', patch)
  }

  // Stop a chat's team in one request: everything under the chat that runs,
  // and the chat itself with `includeSelf`. The daemon answers `{stopped}`
  // and, from the version that stops roots first, `{members}` with each
  // one's outcome; stop-tree.js reads both.
  stopTree(id, { includeSelf = false } = {}) {
    return this.call(
      'POST',
      `/sessions/${seg(id)}/team/stop`,
      { include_self: Boolean(includeSelf), request_id: newRequestId() },
      { timeoutMs: STOP_TIMEOUT_MS },
    )
  }

  // Git status + diff for a worker under a lead chat.
  workerDiff(leadId, workerId, { stat = false } = {}) {
    const query = stat ? '?stat=true' : ''
    return this.call('GET', `/sessions/${seg(leadId)}/team/diff/${seg(workerId)}${query}`)
  }

  // Remove a finished worker's isolated git worktree directory (branch preserved).
  // An idle worker is stopped first. Work the worker never committed makes the
  // daemon refuse with `code: 'uncommitted_changes'`; `force` discards it.
  cleanWorkerWorktree(leadId, workerId, { force = false } = {}) {
    return this.call(
      'POST',
      `/sessions/${seg(leadId)}/team/clean/${seg(workerId)}`,
      force ? { force: true } : {},
    )
  }

  // Interrupt the running turn - the harness cancels, the session stays
  // alive for the next message. Unlike stop, nothing dies.
  interrupt(id) {
    return this.call('POST', `/sessions/${seg(id)}/interrupt`, { request_id: newRequestId() })
  }

  // The chat's queue - the daemon keeps it, so every device sees the same
  // one. A queued message runs as its own turn when the running one ends.
  // An answer that never came is asked about as for `prompt`.
  queue(id, text, mentionedChats = [], attachments = [], { requestId = null, elsewhere = false } = {}) {
    const body = this.messageBody(text, mentionedChats, attachments, requestId)
    const asked = this.sendMessage(
      `/sessions/${seg(id)}/queue`,
      body,
      attachments.length ? UPLOAD_TIMEOUT_MS : CALL_TIMEOUT_MS,
    )
    return this.settled(
      body.request_id,
      asked,
      (receipt) => (receipt.status === 'completed' ? receipt : null),
      { ask: !elsewhere },
    )
  }

  queueRemove(id, item) {
    return this.call('POST', `/sessions/${seg(id)}/queue/${seg(item)}/remove`, { request_id: newRequestId() })
  }

  // Steer may start a stopped chat first - the boot budget, like resume.
  queueSteer(id, item) {
    return this.call(
      'POST',
      `/sessions/${seg(id)}/queue/${seg(item)}/steer`,
      { request_id: newRequestId() },
      { timeoutMs: BOOT_TIMEOUT_MS },
    )
  }

  queueResume(id) {
    return this.call('POST', `/sessions/${seg(id)}/queue/resume`, { request_id: newRequestId() }, { timeoutMs: BOOT_TIMEOUT_MS })
  }

  // A message straight into the running turn, never through the queue.
  steer(id, text, mentionedChats = [], attachments = [], { dismissQuestions = false, requestId = null, elsewhere = false } = {}) {
    const body = this.messageBody(text, mentionedChats, attachments, requestId)
    const asked = this.sendMessage(
      `/sessions/${seg(id)}/steer`,
      { ...body, ...(dismissQuestions && { dismiss_questions: true }) },
      BOOT_TIMEOUT_MS,
    )
    return this.settled(
      body.request_id,
      asked,
      (receipt) => (receipt.status === 'completed' ? receipt : null),
      { ask: !elsewhere },
    )
  }

  // Start the App of a chat the user is about to begin, asked for as
  // `createSession` will ask for the chat. It answers at once.
  startEarly(chat) {
    return this.call('POST', '/sessions/early', newChatBody(newRequestId(), chat))
  }

  // Start a stopped chat's App before its next message.
  wake(id) {
    return this.call('POST', `/sessions/${seg(id)}/wake`, {}, { timeoutMs: BOOT_TIMEOUT_MS })
  }

  // Resuming boots the harness again (the same cold-start window as
  // creating) - the boot budget.
  resume(id) {
    return this.call('POST', `/sessions/${seg(id)}/resume`, { request_id: newRequestId() }, { timeoutMs: BOOT_TIMEOUT_MS })
  }

  decisions(id) {
    return this.call('GET', `/sessions/${seg(id)}/decisions`)
  }

  // ---- machines ----

  machines() {
    return this.call('GET', '/machines')
  }

  createMachine({ name, platform }) {
    return this.call('POST', '/machines', { request_id: newRequestId(), name, platform })
  }

  removeMachine(id) {
    return this.call('DELETE', `/machines/${seg(id)}?request_id=${encodeURIComponent(newRequestId())}`)
  }

  // The long one: an installer runs minutes - the receipt carries the
  // wait. `withRuntime` is the human's go-ahead to set up a runtime the
  // harness needs (pi's Node.js); the daemon never assumes it. No
  // timeout here: the wait is the contract (the daemon holds its own
  // 600 s limit).
  installHarness(machineId, harnessId, { withRuntime = false } = {}) {
    return this.call(
      'POST',
      `/machines/${seg(machineId)}/harnesses`,
      {
        request_id: newRequestId(),
        harness: harnessId,
        with_runtime: withRuntime,
      },
      { timeoutMs: INSTALL_TIMEOUT_MS },
    )
  }

  updateHarness(machineId, harnessId) {
    return this.call(
      'POST',
      `/machines/${seg(machineId)}/harnesses/${seg(harnessId)}/update`,
      { request_id: newRequestId() },
      { timeoutMs: INSTALL_TIMEOUT_MS },
    )
  }

  checkAppUpdates() {
    return this.call('POST', '/harnesses/updates/check', null, { timeoutMs: CLOUD_TIMEOUT_MS })
  }

  // ---- plugins (Plugins) ----

  plugins() {
    return this.call('GET', '/plugins')
  }

  // Reading a plugin fetches it first - a clone or a download can take a
  // while - and installs nothing; the answer is what it asks for.
  stagePlugin(source) {
    return this.call('POST', '/plugins/stage', { request_id: newRequestId(), source }, { timeoutMs: 180_000 })
  }

  // Installing takes the staged copy and runs whatever makes the plugin
  // - for a marketplace entry, an install command that can take minutes
  // (the review screen says it runs again each time a Claude chat starts).
  // No client timeout, like the harness installer: the daemon holds its
  // own limit, and a client that gave up first would report a failure
  // while the install finished without anyone to show it.
  // `where` is who it is for: { scope: 'global' | 'machine' |
  // 'project_local' | 'project', project } - the daemon's default is this
  // machine. It never names a power: those are the reviewed plugin's own.
  installStagedPlugin(stageId, { scope, project } = {}) {
    return this.call(
      'POST',
      `/plugins/stage/${seg(stageId)}/install`,
      { request_id: newRequestId(), ...(scope ? { scope } : {}), ...(project ? { project } : {}) },
      { timeoutMs: INSTALL_TIMEOUT_MS },
    )
  }

  cancelStagedPlugin(stageId) {
    return this.call('POST', `/plugins/stage/${seg(stageId)}/cancel`, { request_id: newRequestId() })
  }

  // An installed plugin's id is name@marketplace; a built-in's is the
  // harness id.
  setPluginEnabled(id, enabled) {
    return this.call('POST', `/plugins/${seg(id)}/enabled`, { request_id: newRequestId(), enabled })
  }

  // Removing deletes the plugin's whole directory: a large plugin on a
  // slow disk can outlast the normal budget, and a timeout would report a
  // failure for a removal that happened. Bounded rather than exempt,
  // because a daemon that is hung should still give the pane its answer.
  removePlugin(id) {
    return this.call('POST', `/plugins/${seg(id)}/remove`, { request_id: newRequestId() }, { timeoutMs: 180_000 })
  }

  // ---- JavaScript plugins (the frames the console hosts) ----
  //
  // A plugin's frame never holds the token: the console makes each of these
  // calls itself and hands the frame only the answer.

  // One of a plugin's own files, as bytes: its page, its scripts and
  // pictures.
  async pluginFile(id, path) {
    const segments = String(path).split('/').map(encodeURIComponent).join('/')
    const linked = linkAbort({ timeoutMs: CALL_TIMEOUT_MS })
    let response
    let bytes = null
    try {
      response = await this.fetch(`${this.url}${this.prefix}/plugins/${seg(id)}/files/${segments}`, {
        headers: { Authorization: `Bearer ${this.token}` },
        signal: linked.signal ?? undefined,
      })
      if (response.ok) bytes = await response.arrayBuffer()
    } catch (err) {
      if (linked.timedOut || err?.name === 'TimeoutError' || err?.name === 'AbortError') throw timedOut()
      throw err
    } finally {
      linked.detach()
    }
    if (!response.ok) {
      let words = null
      try {
        words = (await response.json())?.error ?? null
      } catch {
        /* not JSON: the status says it */
      }
      const error = new Error(words ?? `HTTP ${response.status}`)
      error.status = response.status
      throw error
    }
    return { type: response.headers.get('content-type') ?? '', bytes }
  }

  // The settings a plugin declares: every value, and for each secret only
  // whether it is set - a secret never comes back to the console.
  pluginSettings(id) {
    return this.call('GET', `/plugins/${seg(id)}/settings`)
  }

  // A secret is replaced only when `values` names it; null puts a value
  // back to its default (a secret, to unset).
  savePluginSettings(id, values) {
    return this.call('POST', `/plugins/${seg(id)}/settings`, { request_id: newRequestId(), values })
  }

  // A plugin's request, made by the daemon (only for a plugin given the
  // network). A transcription can take a while: the daemon allows up to
  // five minutes, and this waits a little longer than that.
  pluginFetch(id, request) {
    return this.call('POST', `/plugins/${seg(id)}/fetch`, request, { timeoutMs: 330_000 })
  }

  // The user's voice models, for a plugin given them. The daemon picks the
  // model, checks the power, and never answers with an address or a key. With
  // nothing chosen each fails with code `no_model`.
  pluginVoiceModel(id, kind) {
    return this.call('GET', `/plugins/${seg(id)}/voice/${seg(kind)}`)
  }

  pluginTranscribe(id, request) {
    return this.call('POST', `/plugins/${seg(id)}/transcribe`, request, { timeoutMs: 330_000 })
  }

  pluginSpeak(id, request) {
    return this.call('POST', `/plugins/${seg(id)}/speak`, request, { timeoutMs: 330_000 })
  }

  // One of the bridge's chat calls (chats/list, chats/read, chats/start,
  // chats/prompt, chats/stop). The daemon checks the power from the install
  // record, and keeps a project's plugin inside its project.
  pluginCall(id, method, params = {}) {
    return this.call('POST', `/plugins/${seg(id)}/call`, { method, params })
  }

  // Where folders on this computer stand in git: { places: { path: { branch,
  // detached, worktree, root, main } | null } }. Read from git's own files.
  gitPlaces(paths) {
    return this.call('POST', '/git/places', { paths })
  }

  // A project folder's diff against HEAD, before any chat works in it:
  // { diff, truncated }, or { files } alone with `stat`.
  folderDiff(cwd, { stat = false } = {}) {
    const query = new URLSearchParams({ cwd, ...(stat ? { stat: 'true' } : {}) })
    return this.call('GET', `/git/diff?${query}`, undefined, { timeoutMs: stat ? 35_000 : 130_000 })
  }

  // ---- a chat's own git (the Changes view's Git side) ----

  // Branch, upstream, ahead/behind, changed files, remote, the commits a pull
  // request would carry, and the chat's RMA worktree, read where the chat runs.
  chatGit(id) {
    return this.call('GET', `/sessions/${seg(id)}/git`)
  }

  // The real diff of the chat's folder against HEAD, untracked files included.
  chatGitDiff(id) {
    return this.call('GET', `/sessions/${seg(id)}/git/diff`, undefined, { timeoutMs: 130_000 })
  }

  // Stage every change in the chat's folder and commit it.
  // The repository's commit hooks run too, so it may take minutes.
  chatGitCommit(id, message) {
    return this.call('POST', `/sessions/${seg(id)}/git/commit`, { message }, { timeoutMs: 610_000 })
  }

  // Push the chat's branch; the first push sets its upstream. Never forces.
  chatGitPush(id) {
    return this.call('POST', `/sessions/${seg(id)}/git/push`, {}, { timeoutMs: 200_000 })
  }

  // Push when needed, then open a GitHub pull request with this machine's gh.
  chatGitPullRequest(id, { title, body = '', draft = false, base = null }) {
    return this.call(
      'POST',
      `/sessions/${seg(id)}/git/pr`,
      { title, body, draft, ...(base ? { base } : {}) },
      { timeoutMs: 260_000 },
    )
  }

  // Move a worktree chat back to its folder and remove its clean worktree.
  // A worktree holding files git ignores is refused (code `ignored-files`,
  // with the list) until `discardIgnored` says they may go with it.
  chatGitRemoveWorktree(id, { discardIgnored = false } = {}) {
    return this.call(
      'POST',
      `/sessions/${seg(id)}/git/worktree/remove`,
      discardIgnored ? { discard_ignored: true } : {},
      { timeoutMs: 130_000 },
    )
  }

  // A process plugin's page asking its program (`ui/request`); the daemon
  // waits up to a minute for the program's answer.
  pluginRequest(id, name, params = {}) {
    return this.call('POST', `/plugins/${seg(id)}/request`, { name, params }, { timeoutMs: 70_000 })
  }

  // ---- marketplaces (Plugins > Discover, Marketplaces) ----

  marketplaces() {
    return this.call('GET', '/marketplaces')
  }

  // Every enabled marketplace's entries, from the cached catalogs.
  marketplaceCatalog() {
    return this.call('GET', '/marketplaces/catalog')
  }

  // Adding and refreshing fetch the catalog - a clone can take a while.
  addMarketplace(source) {
    return this.call('POST', '/marketplaces', { request_id: newRequestId(), source }, { timeoutMs: 180_000 })
  }

  refreshMarketplace(name) {
    return this.call(
      'POST',
      `/marketplaces/${seg(name)}/refresh`,
      { request_id: newRequestId() },
      { timeoutMs: 180_000 },
    )
  }

  setMarketplaceEnabled(name, enabled) {
    return this.call('POST', `/marketplaces/${seg(name)}/enabled`, {
      request_id: newRequestId(),
      enabled,
    })
  }

  removeMarketplace(name) {
    return this.call('POST', `/marketplaces/${seg(name)}/remove`, { request_id: newRequestId() })
  }

  // ---- MCP servers (Settings > MCP servers) ----

  mcpServers() {
    return this.call('GET', '/mcp-servers')
  }

  addMcpServer(machineId, { name, detail, command, needsKey, connection }) {
    return this.call('POST', '/mcp-servers', {
      request_id: newRequestId(),
      machine: machineId,
      name,
      detail,
      command,
      needs_key: needsKey,
      connection,
    })
  }

  removeMcpServer(id) {
    return this.call('DELETE', `/mcp-servers/${seg(id)}?request_id=${encodeURIComponent(newRequestId())}`)
  }

  setMcpServerEnabled(id, enabled) {
    return this.call('POST', `/mcp-servers/${seg(id)}/enabled`, {
      request_id: newRequestId(),
      enabled,
    })
  }

  acknowledgeMcpServerKey(id) {
    return this.call('POST', `/mcp-servers/${seg(id)}/key`, { request_id: newRequestId() })
  }

  // ---- automations ----

  automations() {
    return this.call('GET', '/automations')
  }

  // `id` on the body edits; its absence creates.
  saveRule(rule) {
    return this.call('POST', '/automations', {
      request_id: newRequestId(),
      name: rule.name,
      trigger: rule.trigger,
      harness: rule.harness,
      ...(rule.model ? { model: rule.model } : {}),
      ...(rule.effort ? { effort: rule.effort } : {}),
      ...(rule.permission_mode ? { permission_mode: rule.permission_mode } : {}),
      workspace: rule.workspace,
      machine: rule.machine,
      task: rule.task,
      ...(rule.priority ? { priority: rule.priority } : {}),
      // Null is the existing sign-in. Left out, the rule keeps its account.
      ...(rule.app_account_id !== undefined ? { app_account_id: rule.app_account_id } : {}),
      pause_on_failures: rule.pause_on_failures === true,
      // Null is RMA's own time. Left out, the rule keeps what it has.
      ...(rule.quiet_minutes !== undefined ? { quiet_minutes: rule.quiet_minutes } : {}),
      ...(rule.id ? { id: rule.id, enabled: rule.enabled } : {}),
    })
  }

  removeRule(ruleId) {
    return this.call(
      'DELETE',
      `/automations/${seg(ruleId)}?request_id=${encodeURIComponent(newRequestId())}`,
    )
  }

  setRuleEnabled(ruleId, enabled) {
    return this.call('POST', `/automations/${seg(ruleId)}/enabled`, {
      request_id: newRequestId(),
      enabled,
    })
  }

  // Run now creates the chat and delivers the task - a harness boot
  // rides the request, so the boot budget.
  runRule(ruleId) {
    return this.call(
      'POST',
      `/automations/${seg(ruleId)}/run`,
      { request_id: newRequestId() },
      { timeoutMs: BOOT_TIMEOUT_MS },
    )
  }

  // ---- projects ----

  /** The registered projects, daemon-side (the same list every surface reads). */
  async projects({ signal = null } = {}) {
    const rows = navigationList(await this.call('GET', '/projects', null, { signal }), 'project')
    if (rows.some(row => !Array.isArray(row.folders) || row.folders.some(folder => typeof folder !== 'string'))) {
      throw new Error('The background service returned invalid project folders')
    }
    return rows
  }

  /** Register a folder as a project. One folder this release; the array is
   *  the multi-folder future. */
  createProject({ folders }) {
    return this.call('POST', '/projects', {
      request_id: newRequestId(),
      folders,
    })
  }

  /** Unregister - the folder on disk and its chats are untouched. */
  removeProject(projectId) {
    return this.call(
      'DELETE',
      `/projects/${seg(projectId)}?request_id=${encodeURIComponent(newRequestId())}`,
    )
  }

  // The models a harness advertises, in its own words (empty = the slot
  // stays reserved for that harness). The catalog comes from a
  // short-lived harness CLI (a 30 s handshake daemon-side) - the boot
  // budget, so a cold CLI is not cut off mid-handshake.
  models(harnessId) {
    return this.call('GET', `/harnesses/${seg(harnessId)}/models`, null, { timeoutMs: BOOT_TIMEOUT_MS })
  }

  // Capture this harness's catalog again through the plugin's own driver.
  // The daemon refuses with 409 while a chat on the harness is alive and
  // with 503 carrying the driver's sentence when the capture fails; both
  // arrive as error.message. The answer rides the receipt envelope, so the
  // fresh harness row is under `result`. The budget covers the daemon's own
  // 60 s capture deadline plus the handshake around it.
  async catalogRefresh(harnessId) {
    const reply = await this.call(
      'POST',
      `/harnesses/${seg(harnessId)}/catalog/refresh`,
      { request_id: newRequestId() },
      { timeoutMs: 90_000 },
    )
    return reply?.result ?? reply
  }

  /** Ask every App about itself again: the user may have signed in to one in a
      terminal. The next capabilities have the answer. */
  checkApps() {
    return this.call('POST', '/harnesses/check', undefined, { timeoutMs: 45_000 })
  }

  harnessSettings(harnessId) {
    return this.call('GET', `/harnesses/${seg(harnessId)}/settings`)
  }

  /** What the user wants of an App in RMA only; its own files stay as they are. */
  setHarnessPreferences(harnessId, preferences) {
    return this.call('PATCH', `/harnesses/${seg(harnessId)}/preferences`, preferences)
  }

  /** Which Codex to use: 'desktop_app' or 'cli'. Answers once that one was
      asked about itself, which can take a while the first time it starts. */
  chooseCodex(kind) {
    return this.call('PATCH', '/harnesses/codex/preferences', { codex: kind }, { timeoutMs: 60_000 })
  }

  async saveHarnessSettings(harnessId, body) {
    const reply = await this.call('PUT', `/harnesses/${seg(harnessId)}/settings`, {
      request_id: newRequestId(),
      ...body,
    })
    return reply?.result ?? reply
  }

  async harnessProviderAuth(harnessId, body) {
    const reply = await this.call('POST', `/harnesses/${seg(harnessId)}/provider-auth`, {
      request_id: newRequestId(),
      ...body,
    })
    return reply?.result ?? reply
  }

  // ---- custom model endpoints (machine-local, secret-safe) ----

  // The endpoint records on the machine that answers, metadata only -
  // the secret never leaves the daemon. `harness` narrows to one.
  modelEndpoints({ harness = null } = {}) {
    const query = harness ? `?harness=${encodeURIComponent(harness)}` : ''
    return this.call('GET', `/model-endpoints${query}`)
  }

  // Create or replace one endpoint record. `id` edits; without it a new
  // record is made. `authKind` is one of bearer, api_key, none. The
  // answer is the metadata view - the key is never returned.
  saveEndpoint({ id = null, harness, name, baseUrl, modelsPath = null, defaultModel = null, authKind, key = null, enabled = true, isDefault = false }) {
    return this.call('POST', '/model-endpoints', {
      request_id: newRequestId(),
      ...(id ? { id } : {}),
      harness,
      name,
      base_url: baseUrl,
      ...(modelsPath ? { models_path: modelsPath } : {}),
      ...(defaultModel ? { default_model: defaultModel } : {}),
      auth_kind: authKind,
      ...(key ? { key } : {}),
      enabled,
      is_default: isDefault,
    })
  }

  removeEndpoint(id) {
    return this.call('DELETE', `/model-endpoints/${seg(id)}?request_id=${encodeURIComponent(newRequestId())}`)
  }

  setEndpointEnabled(id, enabled) {
    return this.call('POST', `/model-endpoints/${seg(id)}/enabled`, {
      request_id: newRequestId(),
      enabled,
    })
  }

  // Name a harness's machine default endpoint, or clear it with no id.
  setDefaultEndpoint(harness, id = null) {
    return this.call('POST', '/model-endpoints/default', {
      request_id: newRequestId(),
      harness,
      ...(id ? { id } : {}),
    })
  }

  // The models a custom endpoint lists today, fetched live through its
  // own key. A failing gateway answers as an error, never an empty
  // advertisement the picker could mistake for "none".
  endpointModels(id) {
    return this.call('GET', `/model-endpoints/${seg(id)}/models`, null, { timeoutMs: BOOT_TIMEOUT_MS })
  }

  // Point a stopped chat at another model source: a connection id, or 'app'
  // for the App's own. `model` moves with it, so one pick sets both. A live
  // chat answers 409 - stop it first.
  setSessionEndpoint(id, endpointId = null, model = null) {
    return this.call('POST', `/sessions/${seg(id)}/endpoint`, {
      request_id: newRequestId(),
      ...(endpointId ? { endpoint_id: endpointId } : {}),
      ...(model ? { model } : {}),
    })
  }

  // ---- model connections (belong to the machine that answers) ----

  // { connections, chatgpt_sharing }. A key is never part of an answer.
  connections({ signal = null } = {}) {
    return this.call('GET', '/connections', null, { signal })
  }

  // Model servers found on their usual local ports. This computer only.
  detectConnections({ signal = null } = {}) {
    return this.call('POST', '/connections/detect', {}, { signal })
  }

  // Start a check of a saved connection (`connectionId`) or of an address the
  // person typed. The answer carries `check_id`; the steps come from
  // `connectionCheck`.
  startConnectionCheck({ connectionId = null, address = null, key = null, authKind = null, model = null } = {}) {
    return this.call('POST', '/connections/checks', {
      ...(connectionId ? { connection_id: connectionId } : {}),
      ...(address ? { address } : {}),
      ...(key ? { key } : {}),
      ...(authKind ? { auth_kind: authKind } : {}),
      ...(model ? { model } : {}),
    })
  }

  connectionCheck(checkId, { signal = null } = {}) {
    return this.call('GET', `/connections/checks/${seg(checkId)}`, null, { signal })
  }

  // Keep what a check found. The daemon holds the draft and its key, so
  // neither is sent back. `requestId` is the caller's, so a repeated press
  // after a lost answer does not save it twice.
  saveConnection({ checkId, name, useAnyway = false, apps = null, requestId = null }) {
    return this.call('POST', '/connections', {
      request_id: requestId ?? newRequestId(),
      check_id: checkId,
      name,
      ...(useAnyway ? { use_anyway: true } : {}),
      ...(apps ? { apps } : {}),
    })
  }

  // `apps` is { appId: { enabled?, is_default? } }, `modelTypes` { modelId: type }.
  updateConnection(id, { name, enabled, apps, modelTypes } = {}) {
    return this.call('PATCH', `/connections/${seg(id)}`, {
      request_id: newRequestId(),
      ...(name !== undefined ? { name } : {}),
      ...(enabled !== undefined ? { enabled } : {}),
      ...(apps ? { apps } : {}),
      ...(modelTypes ? { model_types: modelTypes } : {}),
    })
  }

  setConnectionKey(id, key, authKind = null) {
    return this.call('POST', `/connections/${seg(id)}/key`, {
      request_id: newRequestId(),
      key,
      ...(authKind ? { auth_kind: authKind } : {}),
    })
  }

  removeConnection(id) {
    return this.call('DELETE', `/connections/${seg(id)}?request_id=${encodeURIComponent(newRequestId())}`)
  }

  // Which model speaks and listens: { speech_to_text, text_to_speech, plugins }.
  modelDefaults({ signal = null } = {}) {
    return this.call('GET', '/model-defaults', null, { signal })
  }

  // `kind` is speech_to_text or text_to_speech; `choice` is
  // { connection_id, model }, or null to clear it. `plugin` scopes the choice.
  setModelDefault(kind, choice = null, { plugin = null } = {}) {
    return this.call('PUT', '/model-defaults', {
      request_id: newRequestId(),
      kind,
      ...(plugin ? { plugin } : {}),
      choice,
    })
  }

  // Voice servers still in a plugin's own old settings: { offers: [{ plugin,
  // address, model, has_key }] }. Answered on this computer only.
  voiceMoves({ signal = null } = {}) {
    return this.call('GET', '/model-defaults/moves', null, { signal })
  }

  // Makes a connection of it and chooses it for that plugin: { connection, defaults }.
  moveVoiceServer(plugin, { requestId = newRequestId() } = {}) {
    return this.call('POST', '/model-defaults/moves', { request_id: requestId, plugin })
  }

  // ---- harness sign-in ----

  appAccounts(harnessId, signal = null) {
    return this.call('GET', `/harnesses/${seg(harnessId)}/accounts`, null, { signal })
  }

  appAccountModels(harnessId, accountId, signal = null) {
    return this.call('GET', `/harnesses/${seg(harnessId)}/accounts/${seg(accountId)}/models`, null, { signal, timeoutMs: BOOT_TIMEOUT_MS })
  }

  createAppAccount(harnessId, label) {
    return this.call('POST', `/harnesses/${seg(harnessId)}/accounts`, {
      request_id: newRequestId(),
      label,
    })
  }

  updateAppAccount(harnessId, accountId, { label, disconnect } = {}) {
    return this.call('PATCH', `/harnesses/${seg(harnessId)}/accounts/${seg(accountId)}`, {
      request_id: newRequestId(),
      label,
      disconnect,
    })
  }

  // First to last. An account left out keeps its place.
  reorderAppAccounts(harnessId, accountIds) {
    return this.call('POST', `/harnesses/${seg(harnessId)}/accounts/order`, {
      request_id: newRequestId(),
      accounts: accountIds,
    })
  }

  // Its chats stay readable. Revoking a plan can wait on the provider.
  removeAppAccount(harnessId, accountId) {
    return this.call('POST', `/harnesses/${seg(harnessId)}/accounts/${seg(accountId)}/remove`, {
      request_id: newRequestId(),
    }, { timeoutMs: BOOT_TIMEOUT_MS })
  }

  startAppAccountSignIn(harnessId, accountId, { method } = {}) {
    return this.call('POST', `/harnesses/${seg(harnessId)}/accounts/${seg(accountId)}/signin`, {
      request_id: newRequestId(),
      method,
    })
  }

  appAccountSignInView(harnessId, accountId, runId, signal = null) {
    return this.call('GET', `/harnesses/${seg(harnessId)}/accounts/${seg(accountId)}/signin/${seg(runId)}`, null, { signal })
  }

  stopAppAccountSignIn(harnessId, accountId, runId) {
    return this.call('POST', `/harnesses/${seg(harnessId)}/accounts/${seg(accountId)}/signin/${seg(runId)}/stop`, {
      request_id: newRequestId(),
    })
  }

  // The code a sign-in page gave the person, for the run that asked for it.
  feedAppAccountSignIn(harnessId, accountId, runId, line) {
    return this.call('POST', `/harnesses/${seg(harnessId)}/accounts/${seg(accountId)}/signin/${seg(runId)}/input`, {
      request_id: newRequestId(),
      line,
    }, { timeoutMs: FEED_TIMEOUT_MS })
  }

  // Only the machine that keeps the key takes one, so this never crosses the relay.
  saveAppAccountKey(harnessId, accountId, { key, extra = null }) {
    return this.call('PUT', `/harnesses/${seg(harnessId)}/accounts/${seg(accountId)}/key`, {
      request_id: newRequestId(),
      key,
      ...(extra ? { extra } : {}),
    }, { timeoutMs: BOOT_TIMEOUT_MS })
  }

  // Start the harness's own login command, relayed: the returned view is
  // the first beat; poll signInView for the CLI's words, feed the human's
  // answers through signInInput.
  startSignIn(harnessId, { method } = {}) {
    return this.call('POST', `/harnesses/${seg(harnessId)}/signin`, {
      request_id: newRequestId(),
      method,
    })
  }

  signInView(harnessId, signal) {
    return this.call('GET', `/harnesses/${seg(harnessId)}/signin`, null, { signal })
  }

  signInInput(harnessId, text) {
    return this.call('POST', `/harnesses/${seg(harnessId)}/signin/input`, {
      request_id: newRequestId(),
      text,
    }, { timeoutMs: FEED_TIMEOUT_MS })
  }

  // Stop a running sign-in relay - the abandoned-browser-flow answer.
  stopSignIn(harnessId, { runId } = {}) {
    return this.call('POST', `/harnesses/${seg(harnessId)}/signin/stop`, {
      request_id: newRequestId(),
      run_id: runId,
    })
  }

  answer(decisionId, response) {
    return this.call('POST', `/decisions/${seg(decisionId)}/answer`, {
      request_id: newRequestId(),
      ...(typeof response === 'string' ? { choice: response } : { reply: response }),
    })
  }

  // The live event stream for one session. `onOpen` confirms the response
  // was accepted; `onEvent` receives each parsed event. The reader keeps
  // going until the connection drops, then reports
  // the last cursor through `onClose(cursor, err)` so the caller can resume
  // with `after` - or stop retrying when `err` carries the daemon's own
  // "no such session" (see sessionGone). The cursor names the last frame
  // that completed: a stream that dies between a frame's `id:` line and its
  // data must not claim that seq, or the resume steps over an event the
  // console never folded and it is lost for good. Returns a stop function.
  events(id, { after = null, onEvent, onOpen, onClose, idleMs = STREAM_IDLE_MS }) {
    const reader = chatFrames(id, after, onEvent)
    const query = reader.cursor() == null ? '' : `?after=${reader.cursor()}`
    return this.follow(`/sessions/${seg(id)}/events${query}`, {
      idleMs,
      onOpen,
      onFrame: reader.read,
      onEnd: (...err) => onClose?.(reader.cursor(), ...err),
    })
  }

  // One SSE request, read until it ends: `onFrame` gets the lines of every
  // finished frame, `onEnd` the error that ended the stream, if one did. The
  // returned function stops it, and then `onEnd` is not called.
  follow(path, { onOpen, onFrame, onEnd, idleMs = STREAM_IDLE_MS }) {
    const controller = new AbortController()
    const run = async () => {
      // The watchdog. Every chunk restarts it and nothing else does: silence
      // past the deadline is a half-open socket, and waiting on a body that
      // will never speak again is the frozen chat. The wait is raced here
      // rather than only aborted, because only a real fetch ties the
      // response body to the signal - the read itself must end either way.
      let quiet = null
      // The watchdog's own error, kept where the catch can find it: aborting
      // a real fetch fails the pending read with an AbortError at once, so
      // that error, not this one, is the one that settles the race below.
      let idleError = null
      const orQuiet = async (answer) => {
        const deadline = new Promise((_, reject) => {
          quiet = setTimeout(() => {
            const error = new Error('the event stream went quiet')
            error.idle = true
            idleError = error
            controller.abort()
            reject(error)
          }, idleMs)
        })
        try {
          return await Promise.race([answer, deadline])
        } finally {
          clearTimeout(quiet)
        }
      }
      let reader = null
      try {
        // No limit on the whole request: its lifetime is the stream itself
        // (the stop handle and the poll decide when it ends). The first
        // answer has the same limit as every later word.
        const response = await orQuiet(this.fetch(`${this.url}${this.prefix}${path}`, {
          headers: { Authorization: `Bearer ${this.token}` },
          signal: controller.signal,
        }))
        if (!response.ok || !response.body) {
          // The status rides the error (the same shape as call()): the
          // close callback must be able to tell a dead session from a
          // dead connection, or a deleted chat retries forever.
          const error = new Error(`SSE HTTP ${response.status}`)
          error.status = response.status
          // The answer's body is never read, so its connection is let go here.
          controller.abort()
          throw error
        }
        reader = response.body.getReader()
        onOpen?.()
        const decoder = new TextDecoder()
        let buffer = ''
        // The frame being read, its lines joined. SSE ends a frame with a
        // blank line, so until that blank line the payload may still be
        // half written - which is why a frame still open when the stream
        // dies is dropped rather than parsed.
        let frame = ''
        while (true) {
          const { done, value } = await orQuiet(reader.read())
          if (done) break
          buffer += decoder.decode(value, { stream: true })
          let index
          while ((index = buffer.indexOf('\n')) >= 0) {
            const line = buffer.slice(0, index).replace(/\r$/, '')
            buffer = buffer.slice(index + 1)
            if (line === '') {
              onFrame(frame)
              frame = ''
            } else {
              frame += (frame ? '\n' : '') + line
            }
          }
        }
        onEnd?.()
      } catch (err) {
        if (idleError || err?.idle) {
          // The watchdog's own close: the caller must see it, or the chat
          // never re-dials and never says anything again. Whichever error
          // won the race, the idle one is the reason.
          reader?.cancel?.().catch(() => {})
          onEnd?.(idleError ?? err)
        } else if (err?.name !== 'AbortError') {
          // Anything that is not this handle's stop reports its error, so
          // the caller can stop retrying when the session is gone.
          onEnd?.(err)
        }
      } finally {
        clearTimeout(quiet)
      }
    }
    run()
    return () => controller.abort()
  }

  // Subscribe to workspace-level revision ticks (`GET /stream`). Calls
  // `onOpen` once headers arrive, `onRevision(rev)` on each revision tick
  // after the initial handshake frame, and `onClose(err)` if the stream ends.
  // `onChanged(kinds)` hears which lists a `data_changed` frame names.
  // Returns a stop function.
  workspaceStream({ onRevision, onChanged, onOpen, onClose, idleMs = STREAM_IDLE_MS, path = '/stream', notifyInitial = false } = {}) {
    const controller = new AbortController()
    const run = async () => {
      let quiet = null
      // As in events(): the abort fails the read first, so the catch needs
      // the watchdog's own error to know this close was the watchdog's.
      let idleError = null
      const orQuiet = async (answer) => {
        const deadline = new Promise((_, reject) => {
          quiet = setTimeout(() => {
            const error = new Error('the workspace stream went quiet')
            error.idle = true
            idleError = error
            controller.abort()
            reject(error)
          }, idleMs)
        })
        try {
          return await Promise.race([answer, deadline])
        } finally {
          clearTimeout(quiet)
        }
      }
      let reader = null
      let lastRev = null
      try {
        const response = await orQuiet(this.fetch(`${this.url}${this.prefix}${path}`, {
          headers: { Authorization: `Bearer ${this.token}` },
          signal: controller.signal,
        }))
        if (!response.ok || !response.body) {
          const error = new Error(`SSE HTTP ${response.status}`)
          error.status = response.status
          // The answer's body is never read, so its connection is let go here.
          controller.abort()
          throw error
        }
        onOpen?.()
        reader = response.body.getReader()
        const decoder = new TextDecoder()
        let buffer = ''
        let frame = ''
        const fold = (text) => {
          const parsed = parseSseFrame(text)
          if (!parsed?.event) return
          if (parsed.event.type === 'data_changed' && Array.isArray(parsed.event.changes)) {
            onChanged?.(parsed.event.changes.map((change) => change?.kind))
          }
          const rev = parseCursor(parsed.event.rev) ?? parsed.seq
          if (rev == null) return
          if (lastRev == null) {
            lastRev = rev
            if (notifyInitial) onRevision?.(rev)
            return
          }
          if (rev > lastRev) {
            lastRev = rev
            onRevision?.(rev)
          }
        }
        while (true) {
          const { done, value } = await orQuiet(reader.read())
          if (done) break
          buffer += decoder.decode(value, { stream: true })
          let index
          while ((index = buffer.indexOf('\n')) >= 0) {
            const line = buffer.slice(0, index).replace(/\r$/, '')
            buffer = buffer.slice(index + 1)
            if (line === '') {
              fold(frame)
              frame = ''
            } else {
              frame += (frame ? '\n' : '') + line
            }
          }
        }
        onClose?.(null)
      } catch (err) {
        if (idleError || err?.idle) {
          reader?.cancel?.().catch(() => {})
          onClose?.(idleError ?? err)
        } else if (err?.name !== 'AbortError') {
          onClose?.(err)
        }
      } finally {
        clearTimeout(quiet)
      }
    }
    run()
    return () => controller.abort()
  }
}
