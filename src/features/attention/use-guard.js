import { useEffect, useRef, useState } from 'react'
import { CLICK_GUARD_MS, armedAt } from './guard.js'

/**
 * For the request `id` on screen: `armed` for the buttons' look to assistive
 * technology, `ready()` to ask at the moment of the click. Restarts whenever
 * the shown request changes.
 */
export function useClickGuard(id) {
  const shown = useRef({ id: null, at: 0 })
  if (shown.current.id !== id) shown.current = { id, at: Date.now() }
  const [armedFor, setArmedFor] = useState(null)
  useEffect(() => {
    const timer = setTimeout(() => setArmedFor(id), CLICK_GUARD_MS)
    return () => clearTimeout(timer)
  }, [id])
  return { armed: armedFor === id, ready: () => armedAt(shown.current.at, Date.now()) }
}
