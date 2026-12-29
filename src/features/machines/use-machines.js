// What each machine says about itself: its release, its disk, its update.
// Read while a page that shows it is on screen, and never in the background.

import { useCallback, useEffect, useEffectEvent, useRef, useState } from 'react'
import { useConsole } from '../../state/console.jsx'
import { isUpdating } from './machine-line.js'

const CALM_MS = 15_000
const BUSY_MS = 2_000

// The last answers, so that a page opened again shows them at once.
const kept = new Map()

/**
 * Answers `{ entries, refresh }`. An entry is `{ state, status, at }`, where
 * `state` is 'ready', 'failed', or 'old' for a machine without these routes.
 * The last status stays while a machine is away, so an update can be followed
 * through its restart.
 */
export function useMachines(machines) {
  const { apiFor, thisDevice, connection } = useConsole()
  const [entries, setEntries] = useState(() => Object.fromEntries(kept))
  const connected = connection.state === 'connected'
  const ids = machines
    .filter((device) => (device.online || device.id === thisDevice) && device.problem !== 'key_changed')
    .map((device) => device.id)
  const asked = ids.join(' ')
  const reading = useRef(new Set())

  const read = useCallback(async (id) => {
    if (reading.current.has(id)) return
    reading.current.add(id)
    let answer
    try {
      const status = await apiFor(id === thisDevice ? null : id).call('GET', '/machine/status')
      answer = { state: 'ready', status }
    } catch (error) {
      answer = { state: error?.status === 404 ? 'old' : 'failed' }
    } finally {
      reading.current.delete(id)
    }
    const status = answer.status ?? (answer.state === 'failed' ? kept.get(id)?.status : null) ?? null
    kept.set(id, { ...answer, status, at: Date.now() })
    setEntries(Object.fromEntries(kept))
  }, [apiFor, thisDevice])

  const refresh = useCallback((id = null) => Promise.all((id ? [id] : asked.split(' ').filter(Boolean)).map(read)), [asked, read])
  const busy = Object.values(entries).some((entry) => isUpdating(entry.status) || entry.status?.update?.state === 'waiting')

  const readAll = useEffectEvent(() => { if (!document.hidden) refresh() })
  useEffect(() => { if (connected) readAll() }, [connected, asked])
  useEffect(() => {
    if (!connected) return undefined
    const timer = setInterval(() => readAll(), busy ? BUSY_MS : CALM_MS)
    const seen = () => readAll()
    document.addEventListener('visibilitychange', seen)
    return () => {
      clearInterval(timer)
      document.removeEventListener('visibilitychange', seen)
    }
  }, [connected, busy])

  return { entries, refresh }
}

/** `when` is 'now', which stops its chats, or 'idle', which waits for them. */
export const startUpdate = (api, version, when) => api.call('POST', '/machine/update', { version, when })
export const cancelUpdate = (api) => api.call('DELETE', '/machine/update')
export const restartMachine = (api) => api.call('POST', '/machine/restart', {})
export const readLog = (api) => api.call('GET', '/machine/log')
export const renameMachine = (api, name) => api.call('PUT', '/machine/name', { name })
