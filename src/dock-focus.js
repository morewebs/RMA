import { useEffect, useRef } from 'react'
import { captureOpener, focusOpener, shouldRestoreFocus } from './dialog-focus.js'

/// Beside the chat the panel takes the focus as it opens and gives it back as
/// it goes, unless the person has moved on to something else by then.
export function useDockFocus(panelRef, docked) {
  const opener = useRef(null)
  const was = useRef(false)
  if (docked && !was.current) opener.current = captureOpener(document.activeElement)
  was.current = docked
  useEffect(() => {
    if (!docked) return undefined
    const panel = panelRef.current
    panel?.focus({ preventScroll: true })
    return () => {
      if (shouldRestoreFocus(panel)) focusOpener(opener.current)
    }
  }, [docked, panelRef])
}
