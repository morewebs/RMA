import { useEffect, useLayoutEffect, useRef } from 'react'
import { createBackStack } from './back.js'
import { isMobile } from './platform.js'

// Keep the same stack through rotation and browser resizes so pending
// history traversals finish even if the phone layout has just closed.
const stack = typeof window === 'undefined' ? null : createBackStack(window.history, { enabled: isMobile })
const onPop = (event) => stack.onPop(event.state)
if (stack) window.addEventListener('popstate', onPop)
if (import.meta.hot) import.meta.hot.dispose(() => window.removeEventListener('popstate', onPop))

export function replaceViewHash(hash) {
  stack?.replaceHash(hash)
}

export function usePhoneHistory(phone) {
  useLayoutEffect(() => {
    stack?.setEnabled(phone)
  }, [phone])
}

/** Holds a back entry for `handler`; returns its release. */
export function pushBack(handler) {
  return stack ? stack.push(handler) : () => {}
}

export function afterBackLayers(action) {
  if (stack) stack.afterBackLayers(action)
  else action()
}

/** Phone Back closes the newest open layer first. */
export function useBack(open, onClose) {
  const latest = useRef(onClose)
  latest.current = onClose
  useEffect(() => {
    if (!open) return undefined
    return pushBack(() => latest.current?.())
  }, [open])
}
