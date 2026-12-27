import { useEffect, useRef } from 'react'
import { haptic } from '../haptics.js'

/**
 * What the hand feels when a chat on screen went from `before` to `now`, each
 * { id, open, asks, failed }: a warning when the App starts to wait for an
 * answer, a success when its reply is finished. Another chat is not news.
 */
export function feltChange(before, now) {
  if (!before || before.id !== now.id) return null
  if (now.asks && now.asks !== before.asks) return 'warning'
  if (before.open && !now.open && !now.failed) return 'success'
  return null
}

/** `asks` is the id of the question or approval that waits, or null. */
export function useChatHaptics({ id, open, asks, failed }) {
  const last = useRef(null)
  useEffect(() => {
    const now = { id, open, asks, failed }
    const kind = feltChange(last.current, now)
    last.current = now
    if (kind && !document.hidden) haptic(kind)
  }, [id, open, asks, failed])
}
