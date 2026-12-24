// The sidebar poll's policy, kept pure so the rule is tested instead of the
// hook. Three questions live here: which lists a beat must hear from before
// it can call the daemon alive, when three beats with no answer mean the
// daemon is gone, and how the beats are spaced so a slow daemon is never
// asked again before it has answered the last ask.
//
// `createBeatLoop` is a plain state machine over an injected timer, which is
// what makes the cadence and the one-beat-at-a-time rule testable with the
// runner's mocked timers (see beat.test.js) rather than with sleeps.

import { nextRetryDelay } from '../api/daemon.js'

// The lists that decide whether a beat heard from the daemon at all. One of
// them answering is enough to keep the banner off: a daemon whose machines
// route throws while its sessions answer is a busy daemon, not a gone one,
// and the next beat reads whichever route was unhappy. The other calls a beat
// makes ride along and never decide this - it is the rule the bare interval
// kept inline, moved here so it can be tested.
export const BEAT_LISTS = ['sessions', 'machines', 'mcpServers', 'automations']

// The beat interval, in ms. Measured from the previous beat settling, not
// from its start: a slow daemon then gets its answer read before the next
// ask, where a fixed interval stacked a second and third beat on top of the
// first and made the slowness worse. A healthy daemon answers in
// milliseconds, so the spacing a user feels is the same.
export const BEAT_INTERVAL_MS = 2500

// Fallback beat interval when the daemon's `/stream` SSE workspace revision
// stream is live: real changes trigger an immediate `kick()`, while this
// safety-net cadence keeps capabilities and liveness verified.
export const BEAT_STREAM_INTERVAL_MS = 15000

// The least time between the end of one beat and the start of a beat a
// revision asked for. Every structural event moves the workspace revision,
// and with a few dozen agents at work one lands during almost every beat: a
// revision then ran the next beat the moment the last one settled, so the
// console asked for every list back to back. A revision after a quiet spell
// is still read at once; a burst is read once more when the gap is up, which
// takes everything the burst changed.
export const NOTIFY_GAP_MS = 750

// How long a reopened workspace stream must stay open before its re-dial
// ladder starts over. A stream that answers and then ends at once (a proxy
// that does not hold SSE open, a daemon shutting down or shedding
// subscribers) otherwise re-dialed at the ladder's first step forever, and
// every open asked for a beat.
export const STREAM_PROVEN_MS = 5000

// Consecutive beats with no answer before the connection is called dead.
// Three beats is about 7.5 s: long enough that one wedged request is not an
// incident, short enough that the banner is on screen while the user is
// still looking at it. One of the four lists answering is enough to keep the
// banner off, so only a beat where all four were silent counts as a miss -
// that is why a partly failing daemon heals rather than flashing an error.
export const MISSES_TO_BANNER = 3

/// What one settled beat heard, from the shape `Promise.allSettled` returns.
/// `answered` is the only field the banner rule reads; `failed` is the list
/// the caller can log or surface, so a single route that throws every beat
/// is not invisible.
export function classifyBeat(results) {
  const seen = results ?? {}
  const answered = BEAT_LISTS.some((name) => seen[name]?.status === 'fulfilled')
  const failed = Object.keys(seen).filter((name) => seen[name]?.status !== 'fulfilled')
  return { answered, failed }
}

/// The connection after a beat, given the connection before it. Returns the
/// miss count to carry and the state to set (`null` leaves it alone), which
/// is exactly the rule the bare interval used to keep inline: an answered
/// beat clears the count and revives an error connection; the third beat
/// with no answer at all is the one that reports the daemon gone, and only
/// from `connected` (a first-run `connecting` state is not an incident).
export function nextConnection(connection, { answered, misses }, threshold = MISSES_TO_BANNER) {
  if (answered) {
    return { misses: 0, state: connection === 'error' ? 'connected' : null }
  }
  const carried = misses + 1
  const gone = carried >= threshold && connection === 'connected'
  return { misses: carried, state: gone ? 'error' : null }
}

/// One poll loop: run a beat, report what it heard, schedule the next one
/// after it settles. `run` returns the allSettled shape; `onBeat` receives
/// `{ answered, failed, misses, connection }` where `connection` is the
/// state to set or null; `currentConnection` is read at settle time so the
/// loop never disagrees with the hook's own state.
///
/// `kick` is the waiting screen's retry: it runs a beat now, but it takes
/// the pending timer's place instead of adding a second loop, and it does
/// nothing while a beat is in flight.
///
/// `notify` is a revision: a beat runs now, or, within `notifyGapMs` of the
/// last one settling (or while one is in flight), once when the gap is up.
///
/// `catchUp(ms)` is a stream that just opened: what changed while it was
/// down was never announced, so a beat runs now (after the one in flight, if
/// there is one), and the loop takes the slower cadence only once a beat has
/// answered. Slowing down on the open alone kept a daemon that came back
/// behind its banner for a whole slow interval. A beat that answered within
/// `notifyGapMs` read nearly everything the open would, so the catch-up then
/// waits out the gap like a revision does.
///
/// `answeredAt` is when the lists were last read before the loop starts (the
/// console's own first reads), so the first stream open does not read them
/// all again at once.
export function createBeatLoop({
  run,
  onBeat,
  currentConnection = () => 'connected',
  intervalMs = BEAT_INTERVAL_MS,
  threshold = MISSES_TO_BANNER,
  notifyGapMs = NOTIFY_GAP_MS,
  answeredAt: answeredBefore = Number.NEGATIVE_INFINITY,
  setTimer = (fn, ms) => setTimeout(fn, ms),
  clearTimer = (id) => clearTimeout(id),
  now = () => Date.now(),
} = {}) {
  let timer = null
  // When the pending timer fires, and whether it is the cadence's own or a
  // revision's trailing beat (which a cadence change must not push back).
  let timerDue = 0
  let timerTrails = false
  let stopped = false
  let inFlight = false
  // A beat asked for while one was in flight: `urgent` runs it as soon as
  // that one settles (a stream that reopened), otherwise after the gap.
  let pendingKick = false
  let pendingUrgent = false
  let settledAt = Number.NEGATIVE_INFINITY
  // When a beat last heard from the daemon.
  let answeredAt = Number.isFinite(answeredBefore) ? answeredBefore : Number.NEGATIVE_INFINITY
  let currentIntervalMs = intervalMs
  // The cadence a catch-up asked for, taken when a beat next answers.
  let intervalOnAnswer = null
  let misses = 0

  const state = () => ({
    misses,
    inFlight,
    stopped,
    scheduled: timer != null,
    intervalMs: currentIntervalMs,
  })

  async function beat() {
    // The guard is what keeps a slow daemon from being asked again before
    // it answered: a beat only ever starts from a settled predecessor.
    if (stopped || inFlight) return
    inFlight = true
    let results = null
    try {
      results = await run()
    } catch {
      // A poll that throws is a poll that heard nothing; the banner rule
      // handles it the way it handles a daemon that answered nothing.
      results = null
    } finally {
      inFlight = false
      settledAt = now()
    }
    if (stopped) return
    const health = classifyBeat(results)
    const verdict = nextConnection(currentConnection(), { answered: health.answered, misses }, threshold)
    misses = verdict.misses
    if (health.answered) answeredAt = settledAt
    if (health.answered && intervalOnAnswer != null) {
      currentIntervalMs = intervalOnAnswer
      intervalOnAnswer = null
    }
    onBeat?.({ ...health, misses, connection: verdict.state })
    if (pendingKick) {
      // A catch-up waits out the gap too when the beat that just settled
      // answered; only one that heard nothing makes it run at once.
      const urgent = pendingUrgent && !health.answered
      pendingKick = false
      pendingUrgent = false
      if (urgent) beat()
      else trail(notifyGapMs)
      return
    }
    schedule()
  }

  function arm(ms, trails) {
    timerDue = now() + ms
    timerTrails = trails
    timer = setTimer(() => {
      timer = null
      timerTrails = false
      beat()
    }, ms)
  }

  function schedule() {
    if (stopped || timer != null) return
    arm(currentIntervalMs, false)
  }

  // A beat once the gap is up: it takes the pending timer's place when it is
  // sooner, and leaves a sooner one alone. A timer kept that way is now the
  // beat the caller asked for, so a cadence change must not push it back.
  function trail(ms) {
    if (stopped) return
    if (timer != null) {
      if (timerDue <= now() + ms) {
        timerTrails = true
        return
      }
      clearTimer(timer)
      timer = null
    }
    arm(ms, true)
  }

  function runNow() {
    if (timer != null) {
      clearTimer(timer)
      timer = null
      timerTrails = false
    }
    beat()
  }

  function notify() {
    if (stopped) return
    if (inFlight) {
      pendingKick = true
      return
    }
    const wait = settledAt + notifyGapMs - now()
    if (wait > 0) trail(wait)
    else runNow()
  }

  return {
    start() {
      schedule()
    },
    setIntervalMs(nextMs) {
      if (stopped || typeof nextMs !== 'number' || nextMs <= 0) return
      // A cadence set outright replaces one a catch-up was waiting to take.
      intervalOnAnswer = null
      if (nextMs === currentIntervalMs) return
      currentIntervalMs = nextMs
      // A revision's trailing beat is sooner than any cadence: it stays.
      if (timer != null && !timerTrails) {
        clearTimer(timer)
        timer = null
        schedule()
      }
    },
    kick() {
      if (stopped || inFlight) return
      runNow()
    },
    notify,
    catchUp(nextMs) {
      if (stopped) return
      intervalOnAnswer = typeof nextMs === 'number' && nextMs > 0 ? nextMs : null
      // The beat it runs is the first news since the stream was down, so it
      // does not wait out the gap, unless a beat answered within it.
      if (inFlight) {
        pendingKick = true
        pendingUrgent = true
        return
      }
      const wait = answeredAt + notifyGapMs - now()
      if (wait > 0) trail(wait)
      else runNow()
    },
    stop() {
      stopped = true
      pendingKick = false
      pendingUrgent = false
      if (timer != null) clearTimer(timer)
      timer = null
    },
    state,
  }
}

/// The daemon's workspace revision stream (`GET /stream`), wired to a beat
/// loop: each revision asks for a beat, an open catches up at once, and the
/// loop polls slowly while the stream is live and at the normal pace while it
/// is down. A close re-dials on the same ladder a chat stream uses, and the
/// ladder starts over only once a stream has stayed open STREAM_PROVEN_MS; an
/// older daemon without the route (404 or 405) is left at the normal pace
/// without retry spam. `onChanged(kinds)` hears which lists the daemon says
/// changed. Returns the function that detaches it.
export function attachWorkspaceStream(
  loop,
  api,
  {
    onChanged = null,
    setTimer = (fn, ms) => setTimeout(fn, ms),
    clearTimer = (id) => clearTimeout(id),
  } = {},
) {
  let stopStream = null
  let retryTimer = null
  let retryDelay = 0
  let provenTimer = null
  let disposed = false
  const unprove = () => {
    if (provenTimer != null) clearTimer(provenTimer)
    provenTimer = null
  }
  const open = () => {
    if (disposed || typeof api?.workspaceStream !== 'function') return
    stopStream = api.workspaceStream({
      onOpen: () => {
        if (disposed) return
        // An answer alone does not prove the stream: one that ends at once
        // keeps climbing the ladder, so its re-dials (and the beat each open
        // asks for) space out instead of coming every 800 ms.
        unprove()
        provenTimer = setTimer(() => {
          provenTimer = null
          retryDelay = 0
        }, STREAM_PROVEN_MS)
        // An open is a moment to catch up, not a reason to poll less: the
        // stream swallows its handshake revision, so nothing else would
        // announce what changed while it was down.
        loop.catchUp(BEAT_STREAM_INTERVAL_MS)
      },
      onRevision: () => {
        if (disposed) return
        loop.notify()
      },
      onChanged: (kinds) => {
        if (!disposed) onChanged?.(kinds)
      },
      onClose: (err) => {
        stopStream = null
        unprove()
        if (disposed) return
        loop.setIntervalMs(BEAT_INTERVAL_MS)
        if (err?.status === 404 || err?.status === 405) return
        retryDelay = nextRetryDelay(retryDelay)
        retryTimer = setTimer(() => {
          retryTimer = null
          open()
        }, retryDelay)
      },
    })
  }
  open()
  return () => {
    disposed = true
    if (retryTimer != null) clearTimer(retryTimer)
    retryTimer = null
    unprove()
    stopStream?.()
    stopStream = null
  }
}
