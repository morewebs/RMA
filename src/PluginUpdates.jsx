// The quiet side of plugin updates: the catalog checks an open console makes,
// and the count badge on the ways into Plugins. Updating stays the user's own
// press, through the same review as an install.

import { useContext, useEffect, useRef } from 'react'
import { ConsoleContext, useConsole } from './state/console.jsx'
import { appIconMachinesToAsk } from './harness-icons.js'
import {
  CHECK_EVERY_MS, availableUpdates, marketplacesToCheck, updateBadgeLabel,
} from './plugin-updates.js'
import './update-badge.css'

export function usePluginUpdateChecks() {
  const {
    api, machineId, marketplaces, plugins, refreshMarketplace,
    sessions, capabilities, capabilitiesFor, thisDevice,
  } = useConsole()
  const tried = useRef(new Map())
  const asked = useRef(new Set())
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

  // A synced chat's App may be a plugin only its own machine has: ask that
  // machine once, for its mark.
  useEffect(() => {
    for (const { machine, harness } of appIconMachinesToAsk({
      sessions, harnesses: capabilities?.harnesses, thisDevice,
    })) {
      const key = `${machine}:${harness}`
      if (asked.current.has(key)) continue
      asked.current.add(key)
      Promise.resolve(capabilitiesFor(machine)).catch(() => {})
    }
  }, [sessions, capabilities, thisDevice, capabilitiesFor])
}

// Laid over its button's corner, so arriving late moves nothing.
export function UpdateBadge() {
  // The sidebar's tiles are also drawn on their own, with no console around.
  const count = availableUpdates(useContext(ConsoleContext)?.catalog)
  if (!count) return null
  const label = updateBadgeLabel(count)
  return (
    <span className="pg-update-badge" title={label}>
      <span aria-hidden="true">{count > 9 ? '9+' : count}</span>
      <span className="pg-update-badge-label">, {label}</span>
    </span>
  )
}
