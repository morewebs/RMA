import { useCallback, useEffect, useRef, useState } from 'react'

// The pickers' and the effort panel's fade-out: --motion-menu-out in base.css.
const EXIT_MS = 90

// One dismissal per workspace composer. A new menu can open before the old
// fade ends; cancel its timer so it cannot close the new menu or open a modal.
export function usePickerDismissal(setPicker) {
  const [exiting, setExiting] = useState(null)
  const pending = useRef(null)
  const clear = useCallback(() => {
    if (pending.current?.timeout != null) clearTimeout(pending.current.timeout)
    pending.current = null
  }, [])
  useEffect(() => clear, [clear])

  const cancelExit = useCallback(() => {
    clear()
    setExiting(null)
  }, [clear])

  const dismiss = useCallback((kind, then) => {
    if (!kind || pending.current?.kind === kind) return
    clear()
    const done = () => {
      pending.current = null
      setExiting(null)
      setPicker((active) => active?.kind === kind ? null : active)
      then?.()
    }
    const reduce = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ||
      document.documentElement.hasAttribute('data-reduce-motion')
    if (reduce) {
      done()
      return
    }
    setExiting(kind)
    pending.current = { kind, timeout: setTimeout(done, EXIT_MS) }
  }, [clear, setPicker])

  return { exiting, cancelExit, dismiss }
}
