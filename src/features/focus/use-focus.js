import { useEffect, useRef, useState } from 'react'
import { focusAvailable, focusCommands, watchFocus } from './focus-ipc.js'

export function useFocus() {
  const [state, setState] = useState(null)
  const [error, setError] = useState(null)
  const [pending, setPending] = useState(false)
  const [subscription, setSubscription] = useState(0)
  const locked = useRef(false)

  const accept = (snapshot) => {
    if (snapshot) setState((current) => !current || snapshot.revision >= current.revision ? snapshot : current)
  }

  useEffect(() => {
    if (!focusAvailable) return
    const stop = watchFocus(accept, setError)
    let mounted = true
    // Some platforms suspend their monotonic sleep during system sleep.
    // Reopening the view asks the shell to settle the wall-clock schedule now.
    const refresh = () => {
      if (document.hidden) return
      focusCommands.read().then((snapshot) => {
        if (mounted) accept(snapshot)
      }).catch((err) => { if (mounted) setError(err) })
    }
    document.addEventListener('visibilitychange', refresh)
    window.addEventListener('focus', refresh)
    return () => {
      mounted = false
      stop()
      document.removeEventListener('visibilitychange', refresh)
      window.removeEventListener('focus', refresh)
    }
  }, [subscription])

  async function dispatch(action, prefs) {
    if (!focusAvailable || locked.current) return false
    locked.current = true
    setPending(true)
    setError(null)
    try {
      accept(await focusCommands[action](prefs))
      return true
    } catch (err) {
      setError(err)
      return false
    } finally {
      locked.current = false
      setPending(false)
    }
  }

  function retry() {
    setError(null)
    setSubscription((count) => count + 1)
  }

  return { state, error, pending, dispatch, retry }
}
