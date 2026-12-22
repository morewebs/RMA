import { useEffect, useRef, useSyncExternalStore } from 'react'
import { revealStore } from './reveal.js'

/** Opens through `setOpen` while `holds(id)` is the asked step, and closes when the ask is withdrawn. */
export function useReveal(holds, setOpen, { close = true } = {}) {
  const id = useSyncExternalStore(revealStore.subscribe, revealStore.read, revealStore.read)
  const wanted = Boolean(id && holds(id))
  const was = useRef(false)
  useEffect(() => {
    if (wanted) setOpen(true)
    else if (was.current && close) setOpen(false)
    was.current = wanted
  }, [wanted]) // eslint-disable-line react-hooks/exhaustive-deps
  return wanted
}
