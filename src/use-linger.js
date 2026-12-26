import { useEffect, useState } from 'react'
import { motionAllowed } from './workspace-motion.js'

/**
 * Whether something that was just closed is still easing away, so what was in
 * it stays drawn until it is gone. `ms` outlasts the ease itself.
 */
export function useLinger(open, ms = 280) {
  const [held, setHeld] = useState(open)
  useEffect(() => {
    if (open) {
      setHeld(true)
      return undefined
    }
    const wait = setTimeout(() => setHeld(false), motionAllowed() ? ms : 0)
    return () => clearTimeout(wait)
  }, [open, ms])
  return held && !open
}
