// The quiet side of plugin updates: the catalog checks an open console makes,
// and the count badge on the ways into Plugins. Updating stays the user's own
// press, through the same review as an install.

import { useContext, useEffect, useRef, useSyncExternalStore } from 'react'
import { ConsoleContext, useConsole } from './state/console.jsx'
import { appIconMachinesToAsk, askForAppIcons } from './harness-icons.js'
import {
  CHECK_EVERY_MS, availableUpdates, badgeCatalog, checkMachineUpdates, marketplacesToCheck,
  knownCatalog, setBadgeMachine, subscribeCatalogs, updateBadgeLabel,
} from './plugin-updates.js'
import { usePageMachine } from './page-machine.js'
import './update-badge.css'

// `remote` is the computer a phone's Plugins page shows ({ id, online }), and
// null wherever that page shows the console's own daemon.
export function usePluginUpdateChecks(remote = null) {
  const {
    api, apiFor, devices, machineId, marketplaces, plugins, refreshMarketplace,
    sessions, capabilities, capabilitiesFor, thisDevice,
  } = useConsole()
  const tried = useRef(new Map())
  const asked = useRef(new Map())
  const check = useRef(null)
  check.current = () => {
    // A name can be on several daemons, so an attempt belongs to one.
    const key = (name) => `${api?.url ?? ''}|${machineId ?? ''}|${name}`
    const names = marketplacesToCheck({
      marketplaces,
      installed: plugins?.installed,
      lastTried: (name) => tried.current.get(key(name)),
    })
    for (const name of names) {
      tried.current.set(key(name), Date.now())
      // Nobody asked for this check: a failure stays on the marketplace's
      // own record, and the next round tries again.
      Promise.resolve(refreshMarketplace(name)).catch(() => {})
    }
  }

  useEffect(() => {
    check.current()
  }, [marketplaces, plugins])

  useEffect(() => {
    const timer = setInterval(() => check.current(), CHECK_EVERY_MS)
    return () => clearInterval(timer)
  }, [])

  const remoteId = remote?.id ?? null
  const remoteOnline = Boolean(remote?.online)

  useEffect(() => {
    setBadgeMachine(remoteId ? (remoteOnline ? remoteId : '') : null)
    return () => setBadgeMachine(null)
  }, [remoteId, remoteOnline])

  useEffect(() => {
    if (!remoteId || !remoteOnline) return undefined
    const run = () => {
      // As quiet as the local check: the next round tries again.
      checkMachineUpdates({ api: apiFor(remoteId), machine: remoteId, tried: tried.current }).catch(() => {})
    }
    run()
    const timer = setInterval(run, CHECK_EVERY_MS)
    return () => clearInterval(timer)
  }, [remoteId, remoteOnline, apiFor])

  // A synced chat's App may be a plugin only its own machine has: ask that
  // machine for its mark.
  useEffect(() => {
    askForAppIcons({
      wanted: appIconMachinesToAsk({ sessions, harnesses: capabilities?.harnesses, thisDevice }),
      asked: asked.current,
      devices,
      capabilitiesFor,
    })
  }, [sessions, capabilities, thisDevice, devices, capabilitiesFor])
}

// Laid over its button's corner, so arriving late moves nothing.
export function UpdateBadge() {
  // The sidebar's tiles are also drawn on their own, with no console around.
  const value = useContext(ConsoleContext)
  // A page about another machine counts that machine's updates.
  const page = usePageMachine()
  const read = () => (page ? knownCatalog(page) : badgeCatalog(value))
  const count = availableUpdates(useSyncExternalStore(subscribeCatalogs, read, read))
  if (!count) return null
  const label = updateBadgeLabel(count)
  return (
    <span className="pg-update-badge" title={label}>
      <span aria-hidden="true">{count > 9 ? '9+' : count}</span>
      <span className="pg-update-badge-label">, {label}</span>
    </span>
  )
}
