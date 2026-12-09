import { useCallback, useEffect, useRef, useState } from 'react'

const EMPTY = []

// Native metadata is a separate read model, never a daemon execution session.
// Keep one subscription for the window and one request chain in flight.
export function useNativeCatalog(api) {
  const [state, setState] = useState(null)
  const [pending, setPending] = useState(false)
  const [error, setError] = useState(false)
  const refresh = useRef(null)
  useEffect(() => {
    if (!api?.ready) return undefined
    const controller = new AbortController()
    const { signal } = controller
    let loading = false
    let queued = false
    let stopped = null
    let timer = null
    let retry = 750

    async function load() {
      if (signal.aborted) return
      if (loading) { queued = true; return }
      loading = true
      try {
        const options = { all: true, limit: 500 }
        const catalog = await api.nativeChats(options, { signal })
        const rows = [...catalog.rows]
        let cursor = catalog.next
        while (cursor && !signal.aborted) {
          const page = await api.nativeChats({ ...options, cursor }, { signal })
          rows.push(...page.rows)
          cursor = page.next
        }
        if (!signal.aborted) setState({ api, ...catalog, rows })
      } catch (failure) {
        if (!signal.aborted && failure.status === 409) queued = true
      } finally {
        loading = false
        if (queued && !signal.aborted) {
          queued = false
          setTimeout(load, 120)
        }
      }
    }
    function connect() {
      if (signal.aborted) return
      stopped = api.nativeChatStream({
        onRevision: () => { retry = 750; load() },
        onClose: (failure) => {
          if (signal.aborted || failure?.status === 404 || failure?.status === 405) return
          timer = setTimeout(() => { load(); connect() }, retry)
          retry = Math.min(retry * 2, 12000)
        },
      })
    }
    refresh.current = load
    connect()
    load()
    return () => {
      controller.abort()
      stopped?.()
      clearTimeout(timer)
      refresh.current = null
    }
  }, [api])

  const configure = useCallback(async (ids, enabled) => {
    if (!api?.ready || !ids.length) return
    setPending(true)
    setError(false)
    try {
      await api.configureNativeChats(ids, enabled)
      refresh.current?.()
    } catch {
      setError(true)
    } finally {
      setPending(false)
    }
  }, [api])
  const data = state?.api === api ? state : null
  return {
    rows: data?.rows ?? EMPTY, sources: data?.sources ?? EMPTY,
    revision: data ? data.epoch + ':' + data.revision : null, pending, error, configure,
  }
}
