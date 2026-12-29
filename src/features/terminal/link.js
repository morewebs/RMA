// One terminal on one screen, over requests that may be slow, come twice or
// get lost. Output is told apart by its place in the whole, and what is typed
// by its number, so nothing shows or runs twice.

import { isAway, tooOld } from '../files/client.js'

const LONG_WAIT_MS = 15_000
const POLL_MS = 250
/** Parts of typing under way at once, so a far machine still feels near. */
const IN_FLIGHT = 3
const PART = 64 * 1024
/** Typed this long ago and never confirmed, it is not typed any more: by now it could do harm. */
export const STALE_MS = 8000
/** Typing that gets no answer for this long goes into silence, and the screen says so. */
const SILENT_MS = 4000
/** Shorter gaps than this are nobody's business. */
const AWAY_MS = 700
const SIZE_MS = 80

/** The console may have few requests open to a computer, and chats need theirs. */
export function createTurns(most) {
  let taken = 0
  return () => {
    if (taken >= most) return null
    taken += 1
    let held = true
    return () => { if (held) { held = false; taken -= 1 } }
  }
}
const longWaits = createTurns(2)

const join = (parts) => {
  const all = new Uint8Array(parts.reduce((sum, part) => sum + part.length, 0))
  let at = 0
  for (const part of parts) { all.set(part, at); at += part.length }
  return all
}
const sameSize = (a, b) => Boolean(a && b) && a.cols === b.cols && a.rows === b.rows

/**
 * `screen` is `{ write(bytes) -> Promise, reset(), resize(cols, rows) }`.
 * `opened` is the size this screen just opened it with; without it, the
 * terminal was there before, and what it wrote so far is drawn first.
 */
export function createLink({ client, id, screen, opened = null, onChange = () => {}, turns = longWaits, now = Date.now, later = setTimeout, cancel = clearTimeout }) {
  const stop = new AbortController()
  const { signal } = stop
  let state = Object.freeze({ phase: opened ? 'live' : 'opening', title: null, ended: null, mine: Boolean(opened), size: opened, lost: false })
  let place = opened ? 0 : null
  let about = null
  let replays = 0
  let shown = true
  let wake = null
  let asking = null
  let failingSince = null

  const rest = (ms) => new Promise((resolve) => {
    const timer = later(done, ms)
    function done() { cancel(timer); if (wake === done) wake = null; resolve() }
    wake = done
  })
  const set = (patch) => {
    if (signal.aborted || Object.entries(patch).every(([key, value]) => Object.is(state[key], value))) return
    state = Object.freeze({ ...state, ...patch })
    onChange(state)
  }

  // ---- the size
  let wanted = opened
  let asked = opened
  let sizedAt = 0
  let sizing = null
  const sendSize = () => {
    if (sizing || !state.mine || !wanted || signal.aborted) return
    sizing = later(async () => {
      const size = wanted
      try {
        const from = await client.resize(id, size.cols, size.rows)
        asked = size
        sizedAt = Math.max(sizedAt, from ?? 0)
      } catch { asked = null } finally { sizing = null }
      if (state.mine && asked && !sameSize(asked, wanted)) sendSize()
    }, SIZE_MS)
  }
  const follow = (head) => {
    const size = { cols: head.cols, rows: head.rows }
    if (sizing || head.about < sizedAt) return
    if (state.mine) {
      if (sameSize(size, asked)) return
      if (!asked) return sendSize()
      // Somebody works with it on another screen now.
      set({ mine: false })
    }
    if (!sameSize(size, state.size)) { set({ size }); screen.resize(size.cols, size.rows) }
  }

  // ---- what it wrote
  const feed = ({ head, bytes }) => {
    if (signal.aborted) return null
    answered()
    let news = null
    if (head.afresh) {
      if (place === null || head.next > place) {
        replays += 1
        screen.reset()
        news = bytes
        place = head.next
      }
    } else if (head.from <= place && head.next > place) {
      news = bytes.subarray(place - head.from)
      place = head.next
    }
    if (about === null || head.about >= about) {
      about = head.about
      follow(head)
      set({ title: head.title, ended: head.ended ?? null })
    }
    if (!news) return null
    const drawn = Promise.resolve(news.length ? screen.write(news) : null)
    return head.afresh ? drawn.finally(() => { replays -= 1 }) : drawn
  }

  // ---- whether it answers
  const answered = () => {
    failingSince = null
    if (state.phase !== 'gone') set({ phase: 'live' })
  }
  // Silence began when the request left, not when it was given up.
  const failed = (err, since = now()) => {
    if (signal.aborted) return false
    if (err?.code === 'gone') { set({ phase: 'gone' }); return false }
    if (tooOld(err)) { set({ phase: 'old' }); return false }
    failingSince ??= since
    if (now() - failingSince >= AWAY_MS || !isAway(err)) set({ phase: 'away' })
    return true
  }

  async function read() {
    let misses = 0
    while (!signal.aborted) {
      if (!shown) { await rest(60_000); continue }
      // After a failure it asks for an answer at once: silence for a while would say nothing.
      const turn = place === null || failingSince !== null ? null : turns()
      asking = new AbortController()
      const ends = AbortSignal.any([signal, asking.signal])
      const from = place
      try {
        const answer = await client.output(id, { from, about, waitMs: turn ? LONG_WAIT_MS : 0 }, ends)
        turn?.()
        misses = 0
        await feed(answer)
        if (state.ended !== null && place === answer.head.next && !answer.bytes.length) return
        if (!turn && from !== null && !answer.bytes.length) await rest(POLL_MS)
      } catch (err) {
        turn?.()
        if (asking.signal.aborted && !signal.aborted) continue
        if (!failed(err)) return
        misses += 1
        await rest(Math.min(4000, 250 * 2 ** misses))
      }
    }
  }

  // ---- what is typed
  let writer = newWriter()
  let number = 0
  let confirmed = false
  let waiting = []
  const flying = new Set()
  function newWriter() { return globalThis.crypto.randomUUID() }
  const forget = () => {
    waiting = []
    flying.clear()
    writer = newWriter()
    number = 0
    confirmed = false
  }
  async function post(part) {
    while (flying.has(part) && !signal.aborted) {
      const sent = now()
      const silence = later(() => { if (!signal.aborted && state.phase === 'live') { failingSince ??= sent; set({ phase: 'away' }) } }, SILENT_MS)
      try {
        const answer = await client.input(id, { writer: part.writer, number: part.number, from: place, about }, part.bytes, signal)
        if (!flying.delete(part)) return
        confirmed = true
        void feed(answer)
        pump()
        return
      } catch (err) {
        if (!failed(err, sent)) return forget()
        if (now() - part.at > STALE_MS || !isAway(err)) {
          // Another part may have said so already.
          if (flying.has(part)) { forget(); set({ phase: 'away', lost: true }) }
          return
        }
        await new Promise((resolve) => later(resolve, 400))
      } finally { cancel(silence) }
    }
  }
  function pump() {
    // The first alone: the machine counts on from whichever comes first.
    while (waiting.length && flying.size < (confirmed ? IN_FLIGHT : 1)) {
      const all = waiting.length === 1 ? waiting[0] : join(waiting)
      waiting = all.length > PART ? [all.subarray(PART)] : []
      const part = { writer, number, bytes: all.subarray(0, PART), at: now() }
      number += 1
      flying.add(part)
      void post(part)
    }
  }

  void read()
  return {
    get: () => state,
    /** False when it cannot be typed now: typing into silence is not kept for later. */
    type(bytes) {
      if (state.phase !== 'live' || state.ended !== null) return false
      this.claim()
      set({ lost: false })
      waiting.push(bytes)
      pump()
      return true
    },
    /** The room this screen has. It is the terminal's size while this is the screen in use. */
    fit(size) {
      if (sameSize(size, wanted)) return
      wanted = size
      if (state.mine) { set({ size }); screen.resize(size.cols, size.rows); sendSize() }
    },
    /** This is the screen in use from now on. */
    claim() {
      if (state.mine || !wanted) return
      set({ mine: true, size: wanted })
      screen.resize(wanted.cols, wanted.rows)
      asked = null
      sendSize()
    },
    /** Whether a question from the program in it is this screen's to answer. */
    answers: () => state.mine && replays === 0 && state.phase === 'live',
    show(on) {
      shown = on
      if (on) wake?.()
      else asking?.abort()
    },
    /** Asks at once: something says the machine is back. */
    poke() { asking?.abort(); wake?.() },
    stop() { stop.abort(new DOMException('closed', 'AbortError')); wake?.() },
  }
}
