// Holds what the person is looking at still while rows appear or go above it.
// The element is measured before a refresh, and the scroll position absorbs
// whatever moved it, for as long as new rows take to unfold.

import { useCallback, useEffect, useLayoutEffect, useRef } from 'react'

const UNFOLD = 320
const HANDS_ON = ['wheel', 'pointerdown', 'keydown', 'touchstart']

function scrollerOf(element) {
  for (let node = element?.parentElement; node; node = node.parentElement) {
    if (/auto|scroll/.test(getComputedStyle(node).overflowY)) return node
  }
  return null
}

// What is under the pointer or the keyboard first, then open rows, then
// whatever is highest on screen; the next one stands in when a row goes away.
function anchorsIn(root, scroller) {
  const box = scroller.getBoundingClientRect()
  const inView = (element) => {
    const { top, bottom } = element.getBoundingClientRect()
    return bottom > box.top && top < box.bottom
  }
  const focused = root.contains(document.activeElement) ? document.activeElement.closest('[data-keep]') : null
  const engaged = [root.querySelector('[data-keep]:hover'), focused, ...root.querySelectorAll('[data-keep][data-open]')]
  const whole = [...root.querySelectorAll('[data-keep]')].filter((element) => element.getBoundingClientRect().top >= box.top)
  return [...engaged, ...whole]
    .filter((element) => element && inView(element))
    .map((element) => ({ element, top: element.getBoundingClientRect().top }))
}

export function useKeepPlace(rootRef) {
  const held = useRef(null)

  const release = useCallback(() => {
    if (!held.current) return
    cancelAnimationFrame(held.current.frame)
    for (const type of HANDS_ON) window.removeEventListener(type, release, true)
    held.current = null
  }, [])

  const settle = useCallback(() => {
    const now = held.current
    if (!now) return
    // Somebody scrolled: their place is the new one.
    const anchor = now.anchors.find(({ element }) => element.isConnected)
    if (!anchor || Math.abs(now.scroller.scrollTop - now.scrolled) > 1) { release(); return }
    const moved = anchor.element.getBoundingClientRect().top - anchor.top
    if (Math.abs(moved) < 1) return
    now.scroller.scrollTop += moved
    now.scrolled = now.scroller.scrollTop
  }, [release])

  const hold = useCallback(() => {
    release()
    const scroller = scrollerOf(rootRef.current)
    const anchors = scroller ? anchorsIn(rootRef.current, scroller) : []
    if (!anchors.length) return
    held.current = { scroller, anchors, scrolled: scroller.scrollTop, frame: 0 }
    for (const type of HANDS_ON) window.addEventListener(type, release, { capture: true, passive: true })
    const until = performance.now() + UNFOLD
    const follow = () => {
      if (!held.current) return
      settle()
      if (!held.current) return
      if (performance.now() > until) release()
      else held.current.frame = requestAnimationFrame(follow)
    }
    held.current.frame = requestAnimationFrame(follow)
  }, [rootRef, release, settle])

  useLayoutEffect(settle)
  useEffect(() => release, [release])
  return hold
}
