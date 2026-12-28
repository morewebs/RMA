// Keeps the list of connected apps, tells of one that waits, and draws the
// dialog that answers it. One sits in the shell of each main window.

import { useEffect, useMemo, useRef, useSyncExternalStore } from 'react'
import { isMobile } from '../../platform.js'
import { useConsole } from '../../state/console.jsx'
import { notify, settle } from '../notify/notify.js'
import AppDialog from './AppDialog.jsx'
import { connectedApps, sourcesKey, sourcesOf } from './apps.js'

const EVERY_MS = 60_000
// A phone and a browser have no apps of their own.
const local = !isMobile && !globalThis.window?.__OPENREMOTE_WEB__

export default function ConnectedAppsWatcher() {
  const { api, apiFor, devices, thisDevice } = useConsole()
  const { rows, open, several } = useSyncExternalStore(connectedApps.subscribe, connectedApps.snapshot)

  const sources = useMemo(() => sourcesOf({ api, apiFor, devices, thisDevice, local }), [api, apiFor, devices, thisDevice])
  const latest = useRef(sources)
  latest.current = sources
  const key = sourcesKey(sources)
  const from = useRef(null)
  useEffect(() => {
    // Another daemon is another list, even under the same name.
    const fresh = from.current !== api
    from.current = api
    void connectedApps.setSources(latest.current, { fresh })
  }, [api, key])

  // This computer says when its list changes. The others are asked now and then.
  useEffect(() => {
    let readAt = Date.now()
    const look = () => {
      if (document.hidden || Date.now() - readAt < EVERY_MS) return
      readAt = Date.now()
      void connectedApps.refresh()
    }
    const timer = setInterval(look, EVERY_MS / 4)
    document.addEventListener('visibilitychange', look)
    return () => {
      clearInterval(timer)
      document.removeEventListener('visibilitychange', look)
    }
  }, [])

  const told = useRef(new Set())
  useEffect(() => {
    const waiting = rows.filter((row) => row.app.state === 'waiting')
    const keys = new Set(waiting.map((row) => `mcp-app:${row.key}`))
    for (const one of told.current) if (!keys.has(one)) settle(one)
    told.current = keys
    for (const row of waiting) {
      notify('app_access', {
        key: `mcp-app:${row.key}`,
        title: `${row.app.name} wants to use RMA`,
        body: several && row.source.name ? `On ${row.source.name}. It can do nothing until you answer.` : 'It can do nothing until you answer.',
        actions: [{ label: 'Review', run: () => connectedApps.ask(row.key) }],
      })
    }
  }, [rows, several])

  return open && <AppDialog key={open.key} row={open} several={several} onClose={connectedApps.close} />
}
