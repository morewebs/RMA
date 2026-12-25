// The polling rules for the browser's device view, as pure functions.
//
// Over the link there is no stream: the console asks a machine for a range of a
// chat's log and asks again later. That makes the schedule a rule worth
// pinning: one poll at a time, catching up after a write, backing off on
// failure, paused when the tab is hidden, and one immediate catch-up when it
// comes back.

/// How long between polls while a chat is open and the tab visible. The daemon
/// keeps no push channel here, so this is the freshness a person gets.
export const POLL_MS = 1000

/// The longest wait between attempts after failures: long enough to stop
/// hammering a machine that is asleep, short enough that a recovered link is
/// noticed while the chat is still on screen.
export const POLL_MAX_MS = 15000

/// The wait before the next poll. A run of failures doubles the base wait up to
/// the ceiling; success resets the run, so the next poll is the normal pace.
export function pollDelay(failures = 0) {
  if (!(failures > 0)) return POLL_MS
  const doubled = POLL_MS * 2 ** Math.min(failures, 8)
  return Math.min(doubled, POLL_MAX_MS)
}

/// Whether a poll may start now. One at a time is the whole point: two pumps
/// would fold the same page twice and double the transcript's live blocks.
export function mayPoll({ open = false, stopped = false, visible = true, inFlight = false } = {}) {
  return Boolean(open) && !stopped && visible && !inFlight
}

/// What a visibility change means. A hidden tab does no work; a tab coming
/// back asks at once rather than waiting out the old timer, because the person
/// is looking at the transcript again.
export function visibilityAction(state) {
  return state === 'hidden' ? 'pause' : 'catch-up'
}

/// How long an open chat may go without an answer before the screen says so.
/// Shorter than one request's own time limit: a request that hangs is the
/// usual way a phone loses its computer.
export const STALE_MS = 8000

export const STALE_NOTE = 'Not up to date. Trying to reach the computer again.'

/// Watches whether an open chat still gets answers, and calls `onChange(true)`
/// once it has waited too long for one, `onChange(false)` with the next answer.
/// The wait starts with the first request after an answer and does not start
/// over when that request fails. A hidden tab asks nothing, so it is not late.
export function staleWatch(onChange, {
  after = STALE_MS,
  document: page = globalThis.document,
  setTimeout: later = globalThis.setTimeout, clearTimeout: cancel = globalThis.clearTimeout,
} = {}) {
  let timer = null
  let stale = false
  const clear = () => {
    if (timer !== null) cancel(timer)
    timer = null
  }
  return {
    asked() {
      if (stale || timer !== null) return
      timer = later(() => {
        timer = null
        if (page?.visibilityState === 'hidden') return
        stale = true
        onChange(true)
      }, after)
    },
    answered() {
      clear()
      if (!stale) return
      stale = false
      onChange(false)
    },
    stop: clear,
  }
}

// Completion-based scheduling prevents slow links from accumulating requests.
// The task gets an AbortSignal: `restart` gives up on a request that hangs.
export function startPolling(task, {
  interval = POLL_MS, maxDelay = POLL_MAX_MS,
  document: page = globalThis.document,
  window: net = globalThis.window,
  setTimeout: later = globalThis.setTimeout, clearTimeout: cancel = globalThis.clearTimeout,
} = {}) {
  let stopped = false
  let inFlight = null
  let timer = null
  let failures = 0
  let catchUp = false
  let request = null
  const visible = () => page?.visibilityState !== 'hidden'
  const refresh = () => {
    if (inFlight) return inFlight
    if (stopped || !visible()) return Promise.resolve()
    cancel(timer)
    timer = null
    catchUp = false
    let result
    request = new AbortController()
    try { result = task(request.signal) } catch (error) { result = Promise.reject(error) }
    inFlight = (async () => {
      try {
        await result
        failures = 0
      } catch (error) {
        failures++
        throw error
      } finally {
        inFlight = null
        if (!stopped && visible()) {
          if (catchUp && failures === 0) tick()
          else timer = later(tick, Math.min(interval * 2 ** Math.min(failures, 8), maxDelay))
        }
      }
    })()
    return inFlight
  }
  const tick = () => { void refresh().catch(() => {}) }
  // A range already in flight may have been read before the write. Unlike a
  // manual refresh, joining it is not enough; request one follow-up read.
  const nudge = () => {
    if (stopped || !visible()) return
    if (inFlight) catchUp = true
    else tick()
  }
  const visibility = () => {
    cancel(timer)
    if (visible()) tick()
  }
  // Asks again now. A request still under way may hang until its time limit,
  // as one does that went out over a network that is gone, so it is given up.
  const restart = () => {
    if (!inFlight) return refresh()
    const old = inFlight
    request.abort()
    return old.then(() => {}, () => {}).then(refresh)
  }
  // A phone back on a network does not wait out the backoff either.
  const online = () => { void restart().catch(() => {}) }
  page?.addEventListener('visibilitychange', visibility)
  net?.addEventListener?.('online', online)
  tick()
  const stop = () => {
    stopped = true
    cancel(timer)
    page?.removeEventListener('visibilitychange', visibility)
    net?.removeEventListener?.('online', online)
  }
  return { stop, refresh, restart, nudge }
}
