// Installing RMA on other machines over SSH. This computer's daemon does the
// work, so it goes on when the window that started it is closed, and every
// view that shows it reads the same list.

import { useCallback, useEffect, useSyncExternalStore } from 'react'
import { hasTauri } from '../../pick-folder.js'
import { isMobile } from '../../platform.js'
import { useConsole } from '../../state/console.jsx'

const POLL_MS = 1_000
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
  const { api, connection } = useConsole()
  const setup = useSyncExternalStore(subscribe, () => state, () => state)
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

  const post = useCallback(async (path, body = {}) => {
    const answer = await api.call('POST', `/machine-setup${path}`, body)
    await read()
    return answer
  }, [api, read])

  return {
    ...setup,
    // Reads the SSH config, so it is only ever called from a press.
    hosts: useCallback(() => api.call('POST', '/machine-setup/hosts', {}), [api]),
    start: useCallback((hosts, apps) => post('/runs', { hosts, apps }), [post]),
    act: useCallback((id, action, body) => post(`/runs/${encodeURIComponent(id)}/${action}`, body), [post]),
  }
}
