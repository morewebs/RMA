// A folder's rows. What it held last shows at once, and is corrected quietly.

import { useCallback, useEffect, useRef, useState } from 'react'
import { isAway } from './client.js'

const KEPT = 60
const kept = new Map()
const keep = (key, value) => {
  kept.delete(key)
  kept.set(key, value)
  if (kept.size > KEPT) kept.delete(kept.keys().next().value)
}
export const forgetFolders = () => kept.clear()

const NONE = { listing: null, changes: null, error: null }
const AGAIN_MS = 4000

/** Answers `{ listing, changes, error, refresh }` of `path`. `beat` asks again when it moves. */
export function useFolder(client, machine, path, beat) {
  const key = `${machine}\n${path}`
  const [state, setState] = useState(() => ({ key, ...NONE, ...kept.get(key) }))
  const current = state.key === key ? state : { key, ...NONE, ...kept.get(key) }
  const asked = useRef(null)

  const read = useCallback(async () => {
    if (!path) return null
    asked.current?.abort()
    const stop = new AbortController()
    asked.current = stop
    const { signal } = stop
    const show = (patch) => {
      if (signal.aborted) return
      const next = { ...kept.get(key), ...patch }
      if (!patch.error) keep(key, { listing: next.listing, changes: next.changes ?? null })
      setState({ key, ...NONE, ...next })
    }
    try {
      const readAt = Date.now()
      const listing = { ...await client.list(path, { signal }), readAt }
      show({ listing, error: null })
      // Marks come after the names: git can take its time in a large project.
      client.changes(path, { signal }).then((changes) => show({ changes: changes.repository ? changes : null }), () => {})
      return listing
    } catch (err) {
      if (!signal.aborted) show({ error: err })
      return null
    }
  }, [client, key, path])

  useEffect(() => {
    void read()
    return () => asked.current?.abort()
  }, [read, beat])

  useEffect(() => {
    const seen = () => { if (!document.hidden) void read() }
    window.addEventListener('focus', seen)
    return () => window.removeEventListener('focus', seen)
  }, [read])

  const away = current.error && isAway(current.error)
  useEffect(() => {
    if (!away) return undefined
    const timer = setInterval(() => void read(), AGAIN_MS)
    return () => clearInterval(timer)
  }, [away, read])

  return { listing: current.listing, changes: current.changes, error: current.error, refresh: read }
}

/** Home, disks and the usual folders of a machine. */
export function usePlaces(client, machine, enabled = true) {
  const key = `${machine}\n#places`
  const [state, setState] = useState(() => ({ key, places: kept.get(key) ?? null, error: null }))
  const [tries, setTries] = useState(0)
  useEffect(() => {
    if (!enabled) return undefined
    const stop = new AbortController()
    let timer = null
    client.places({ signal: stop.signal }).then((places) => {
      keep(key, places)
      setState({ key, places, error: null })
    }, (error) => {
      if (stop.signal.aborted) return
      setState({ key, places: kept.get(key) ?? null, error })
      if (isAway(error)) timer = setTimeout(() => setTries((n) => n + 1), AGAIN_MS)
    })
    return () => { stop.abort(); clearTimeout(timer) }
  }, [client, key, enabled, tries])
  return state.key === key ? state : { places: kept.get(key) ?? null, error: null }
}
