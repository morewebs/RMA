// Installing RMA on other machines over SSH. This computer's daemon does the
// work, so it goes on when the window that started it is closed, and every
// view that shows it reads the same list.

import { useCallback, useEffect, useMemo, useSyncExternalStore } from 'react'
import { hasTauri } from '../../pick-folder.js'
import { isMobile } from '../../platform.js'
import { useConsole } from '../../state/console.jsx'

const POLL_MS = 1_000
const LIST_MS = 2_000
const NOTHING = { runs: [], supported: null }

let state = NOTHING
const listeners = new Set()
const publish = (next) => {
  state = next
  for (const listener of [...listeners]) listener()
}
const subscribe = (listener) => {
  listeners.add(listener)
  return () => listeners.delete(listener)
}

export const isMoving = (run) => ['connecting', 'installing', 'joining', 'apps'].includes(run.state)

/** Only the desktop app has a computer of its own to connect from. */
export const canSetUp = ({ web = false } = {}) => Boolean(hasTauri && !isMobile && !web)

export function useSetup(on) {
  const { api, connection, devices, refreshCloud } = useConsole()
  const setup = useSyncExternalStore(subscribe, () => state, () => state)
  // Ready is what the console can start a chat on, not what the installer says.
  const runs = useMemo(() => setup.runs.map((run) => {
    if (run.state !== 'ready') return run
    const device = (devices ?? []).find((row) => row.id === run.device_id)
    return device?.online ? run : { ...run, state: 'joining' }
  }), [setup.runs, devices])
  const connected = connection.state === 'connected'

  const read = useCallback(async () => {
    try {
      const answer = await api.call('GET', '/machine-setup')
      publish({ runs: answer?.runs ?? [], supported: true })
    } catch (error) {
      if (error?.status === 404) publish({ runs: [], supported: false })
    }
  }, [api])

  useEffect(() => { if (on && connected) read() }, [on, connected, read])
  const moving = on && connected && setup.runs.some(isMoving)
  useEffect(() => {
    if (!moving) return undefined
    const timer = setInterval(read, POLL_MS)
    return () => clearInterval(timer)
  }, [moving, read])

  const listing = on && connected && runs.some((run) => run.state === 'joining')
  useEffect(() => {
    if (!listing) return undefined
    refreshCloud()
    const timer = setInterval(refreshCloud, LIST_MS)
    return () => clearInterval(timer)
  }, [listing, refreshCloud])

  const post = useCallback(async (path, body = {}) => {
    const answer = await api.call('POST', `/machine-setup${path}`, body)
    await read()
    return answer
  }, [api, read])

  return {
    runs,
    supported: setup.supported,
    // Reads the SSH config, so it is only ever called from a press.
    hosts: useCallback(() => api.call('POST', '/machine-setup/hosts', {}), [api]),
    start: useCallback((hosts, apps) => post('/runs', { hosts, apps }), [post]),
    act: useCallback((id, action, body) => post(`/runs/${encodeURIComponent(id)}/${action}`, body), [post]),
  }
}
