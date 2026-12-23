// What the island does with its state machine: the sounds, the pin and the
// pointer. No DOM, so it runs under node.

import { IslandStateMachine } from './fsm.js'

export function createIslandController({ play = () => {}, hushed = () => false, ...clock } = {}) {
  // Quiet hours silence the island's own cues; it still moves.
  const cue = (name) => { if (!hushed()) play(name) }
  const fsm = new IslandStateMachine(clock)
  const listeners = new Set()
  let inside = false
  // A request folded for later keeps its pin while the island is compact.
  let held = false
  // A system dialog or a drag holds the island open for as long as it lasts.
  let busy = false
  let value = null

  const read = () => ({
    state: fsm.state,
    pinned: fsm.pinned,
    autoFoldDueAt: fsm.autoFoldDueAt,
    autoFoldSeconds: fsm.autoFoldSeconds,
    inside,
  })
  value = read()

  function emit() {
    const next = read()
    if (Object.keys(next).every((key) => next[key] === value[key])) return
    value = next
    for (const listener of [...listeners]) listener()
  }

  fsm.onTransition = (from, to) => {
    if (to === 'open') cue('open')
    if (from === 'open') {
      cue('close')
      if (!held && !busy) fsm.pinned = false
    }
    if (from === 'folded' && to === 'compact') cue('peek')
    // Arriving where the pointer is not counts as the pointer leaving.
    if ((to === 'compact' || to === 'open') && !inside) fsm.pointerLeft()
    emit()
  }

  const act = (fn) => (...args) => {
    fn(...args)
    emit()
  }

  return {
    snapshot: () => value,
    subscribe(listener) {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
    setPrefs: act(({ openOnHover = false, autoFoldSeconds = 15, foldAwayMinutes = 3 }) => {
      fsm.openOnHover = openOnHover
      fsm.autoFoldSeconds = autoFoldSeconds
      fsm.foldAwaySeconds = foldAwayMinutes * 60
    }),
    /** Where the pointer is now; only a crossing is news. */
    pointer: act((on) => {
      if (on === inside) return
      inside = on
      if (on) fsm.pointerEntered()
      else fsm.pointerLeft()
    }),
    /**
     * The shell saw the pointer on the folded window, so it is on the island:
     * the next report from elsewhere is a leave, which drops a hover-open.
     */
    wake: act(() => {
      if (fsm.state !== 'folded') return
      inside = true
      fsm.pointerEntered()
    }),
    /** A pointer press on the shape. */
    press: act(() => {
      fsm.userInteracted()
      if (fsm.state !== 'open') fsm.click()
    }),
    reveal: act(() => fsm.reveal()),
    /** A request: open on its card from any state and stay until it is answered. */
    alert: act(() => {
      held = true
      fsm.pinned = true
      if (fsm.state === 'open') fsm.cancelTimers()
      else fsm.forceOpen()
    }),
    /** The request is gone: unpinned, and the usual countdowns start if the pointer is elsewhere. */
    endAlert: act(() => {
      held = false
      fsm.pinned = false
      if (!inside) fsm.pointerLeft()
    }),
    /** The global shortcut: answers whether the island is now open, to take the keyboard. */
    toggle: () => {
      const opening = fsm.state !== 'open'
      if (opening) fsm.forceOpen()
      else {
        busy = false
        fsm.pinned = held
        fsm.forceCompact()
      }
      emit()
      return opening
    },
    /** Asked for by its own shortcut: open, or stay open, whatever it was doing. */
    openNow: act(() => {
      if (fsm.state === 'open') fsm.cancelTimers()
      else fsm.forceOpen()
      if (!inside) fsm.pointerLeft()
    }),
    setPinned: act((on) => {
      // A waiting request is pinned until it is answered.
      if (held) return
      fsm.pinned = on
      if (on) fsm.cancelTimers()
      else if (!inside && fsm.state === 'open') fsm.pointerLeft()
    }),
    /** Stays open while something outside its shape is being used. */
    holdOpen: act((on) => {
      if (on === busy) return
      busy = on
      if (on) {
        fsm.pinned = true
        if (fsm.state === 'open') fsm.cancelTimers()
        else fsm.forceOpen()
      } else {
        fsm.pinned = held
        if (!inside) fsm.pointerLeft()
      }
    }),
    /** Typing counts as being there: the countdown starts again. */
    touch: act(() => {
      if (fsm.state === 'open' && !inside && !fsm.pinned) fsm.pointerLeft()
    }),
    /** The fold button and Esc. A waiting request is folded, never dropped. */
    collapse: act(({ requestWaiting = false } = {}) => {
      held ||= requestWaiting
      busy = false
      fsm.pinned = held
      fsm.forceCompact()
    }),
    dispose: () => fsm.cancelTimers(),
  }
}
