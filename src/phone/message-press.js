import { useEffect, useMemo, useRef } from 'react'
import { haptic } from '../haptics.js'

const HOLD_MS = 420
const SLOP = 10

// What answers a press itself: a control, or a message whose words are being selected.
const OWN_PRESS = 'button, input, textarea, select, summary, [role="button"], [contenteditable="true"], [data-selecting]'

/**
 * A finger held still on something, told from a tap, a scroll and a pinch.
 * `find(target)` says what is there, or null to leave the press alone.
 * `held(what)` runs once, while the finger is still down.
 */
export function createHold({ find, held, wait = setTimeout, stop = clearTimeout }) {
  let press = null
  const cancel = () => {
    if (press) stop(press.timer)
    press = null
  }
  return {
    cancel,
    down(event) {
      cancel()
      if (!event.isPrimary || event.pointerType === 'mouse') return
      const what = find(event.target)
      if (!what) return
      press = { x: event.clientX, y: event.clientY, timer: wait(() => { press = null; held(what) }, HOLD_MS) }
    },
    move(event) {
      if (press && Math.hypot(event.clientX - press.x, event.clientY - press.y) > SLOP) cancel()
    },
  }
}

/** The message under `target`: its id, its element, and the web link pressed in it. */
export function pressedMessage(target) {
  if (!target?.closest || target.closest(OWN_PRESS)) return null
  const element = target.closest('[data-search-message]')
  if (!element) return null
  const link = target.closest('a[href]')?.getAttribute('href')
  return { id: element.dataset.searchMessage, element, link: /^https?:/.test(link ?? '') ? link : null }
}

/** Handlers for a thread whose messages open a menu when held. */
export function useMessagePress(enabled, onHeld) {
  const latest = useRef(onHeld)
  latest.current = onHeld
  const hold = useMemo(() => createHold({
    find: pressedMessage,
    held: (message) => {
      if (latest.current(message) === false) return
      haptic('tick')
      swallowRelease()
    },
  }), [])
  useEffect(() => hold.cancel, [hold, enabled])
  if (!enabled) return null
  return {
    onPointerDown: hold.down,
    onPointerMove: hold.move,
    onPointerUp: hold.cancel,
    onPointerCancel: hold.cancel,
    // The system's own long-press menu, except where words are being selected.
    onContextMenu: (event) => { if (!event.target.closest('[data-selecting]')) event.preventDefault() },
  }
}

// The finger that opened the menu still has to lift, and must not click the
// link or the row it lifts from.
function swallowRelease() {
  const block = (event) => { event.preventDefault(); event.stopPropagation() }
  const done = () => setTimeout(() => {
    window.removeEventListener('click', block, true)
    window.removeEventListener('pointerup', done, true)
    window.removeEventListener('pointercancel', done, true)
  }, 60)
  window.addEventListener('click', block, true)
  window.addEventListener('pointerup', done, true)
  window.addEventListener('pointercancel', done, true)
}

/**
 * Leaves one message's words to the system's own selection, until a tap
 * elsewhere. The first word is the person's to press: a selection made by the
 * page gets no handles and no menu on Android.
 */
export function selectWords(element, onEnd) {
  document.activeElement?.blur?.()
  element.dataset.selecting = ''
  let from = null
  const down = (event) => { from = element.contains(event.target) ? null : event }
  const up = (event) => {
    if (from && Math.hypot(event.clientX - from.clientX, event.clientY - from.clientY) <= SLOP) end()
    from = null
  }
  const end = () => {
    delete element.dataset.selecting
    getSelection()?.removeAllRanges()
    window.removeEventListener('pointerdown', down, true)
    window.removeEventListener('pointerup', up, true)
    onEnd?.()
  }
  window.addEventListener('pointerdown', down, true)
  window.addEventListener('pointerup', up, true)
  return end
}
