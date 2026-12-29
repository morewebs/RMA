// A press that takes its own button away must not send the keyboard to the top
// of the document. Focus goes to what took the button's place, else to the
// nearest thing around it, else to the name of the page it was on.

import { useEffect } from 'react'
import { focusables } from '../../dialog-focus.js'

export function useKeptFocus(rootRef) {
  useEffect(() => {
    const root = rootRef.current
    if (!root) return undefined
    let last = null

    const remember = (event) => {
      const element = event.target
      const edge = element.closest('[role="dialog"]') ?? root
      const around = []
      for (let box = element.parentElement; box; box = box === edge ? null : box.parentElement) {
        // The parts of one question stand where its button stood.
        const first = focusables(element.closest('[role="group"]') ?? element)[0] ?? element
        around.push({ box, index: focusables(box).indexOf(first) })
      }
      last = { element, edge, around }
    }
    // Leaving on purpose is not losing it.
    const forget = () => queueMicrotask(() => {
      if (last?.element.isConnected && !last.element.disabled && document.activeElement === document.body) last = null
    })
    const mend = () => {
      if (!last || !last.edge.isConnected) { last = null; return }
      const active = document.activeElement
      if (active && active !== document.body) return
      const { element, edge, around } = last
      if (element.isConnected) {
        if (!element.disabled) element.focus({ preventScroll: true })
        return
      }
      for (const { box, index } of around) {
        if (box === edge || !box.isConnected) continue
        const near = focusables(box)
        const next = near[Math.min(Math.max(index, 0), near.length - 1)]
        if (next) { next.focus({ preventScroll: true }); return }
      }
      const home = edge.querySelector('[data-focus-home]') ?? edge
      home.focus({ preventScroll: true })
    }

    const watcher = new MutationObserver(mend)
    watcher.observe(root, { subtree: true, childList: true, attributes: true, attributeFilter: ['disabled'] })
    root.addEventListener('focusin', remember)
    root.addEventListener('focusout', forget)
    return () => {
      watcher.disconnect()
      root.removeEventListener('focusin', remember)
      root.removeEventListener('focusout', forget)
    }
  }, [rootRef])
}

/** Escape answers a question with no, and goes no further. */
export const onEscape = (cancel) => (event) => {
  if (event.key !== 'Escape' || event.defaultPrevented) return
  event.preventDefault()
  event.stopPropagation()
  cancel()
}
