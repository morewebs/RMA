// The console's side of Models, shared by the desktop and web providers:
// each machine's connections, whether ChatGPT may be used across Apps, and
// the last read that failed.

import { useCallback, useMemo, useRef, useState } from 'react'
import { createConnectionsCache } from './connections-cache.js'

const NONE = Object.freeze([])

/// `clientFor(deviceId)` answers the machine's API and `keyFor(deviceId)` names
/// it. `connections`, `connectionsError` and `chatgptSharing` describe the
/// machine a null id means; `connectionsState(deviceId)` describes any.
export function useConnections({ clientFor, keyFor }) {
  const [entries, setEntries] = useState({})
  const cacheRef = useRef(null)
  cacheRef.current ??= createConnectionsCache(setEntries)
  const cache = cacheRef.current
  // Both are read when a call is made, so the functions below keep their
  // identity and an effect that depends on them does not run in a circle.
  const target = useRef({ clientFor, keyFor })
  target.current = { clientFor, keyFor }

  const connectionsFor = useCallback(async (deviceId = null) => {
    const { clientFor: client, keyFor: key } = target.current
    return cache.get(key(deviceId), () => client(deviceId).connections())
  }, [cache])

  const refreshConnections = useCallback(async (deviceId = null) => {
    const { clientFor: client, keyFor: key } = target.current
    return cache.refresh(key(deviceId), () => client(deviceId).connections())
  }, [cache])

  /// The daemon's own word that this machine's connections changed.
  const connectionsChanged = useCallback(() => {
    const { clientFor: client, keyFor: key } = target.current
    cache.changed(key(null), () => client(null).connections())
  }, [cache])

  const applyConnection = useCallback((deviceId, connection) => {
    cache.apply(target.current.keyFor(deviceId), connection)
  }, [cache])

  const clearConnections = useCallback(() => cache.clear(), [cache])

  const connectionsState = useCallback((deviceId = null) => {
    const entry = entries[target.current.keyFor(deviceId)]
    return {
      connections: entry?.connections ?? null,
      chatgptSharing: entry?.chatgptSharing ?? null,
      error: entry?.error ?? null,
    }
  }, [entries])

  const here = entries[keyFor(null)]
  return useMemo(() => ({
    connections: here?.connections ?? NONE,
    connectionsError: here?.error ?? null,
    chatgptSharing: here?.chatgptSharing ?? null,
    connectionsState,
    connectionsFor,
    refreshConnections,
    applyConnection,
    clearConnections,
    connectionsChanged,
  }), [here, connectionsState, connectionsFor, refreshConnections, applyConnection, clearConnections, connectionsChanged])
}

/// The same calls and values, with a null id meaning `targetId`: what a view
/// scoped to another machine reads (MobileMachineScope.jsx).
export function useScopedConnections(parent, targetId) {
  const {
    connectionsState: stateOf,
    connectionsFor: read,
    refreshConnections: refresh,
    applyConnection: apply,
  } = parent
  // The calls keep their identity while the lists change, as the provider's do.
  const calls = useMemo(() => ({
    connectionsFor: (deviceId = null) => read(deviceId ?? targetId),
    refreshConnections: (deviceId = null) => refresh(deviceId ?? targetId),
    applyConnection: (deviceId, connection) => apply(deviceId ?? targetId, connection),
  }), [read, refresh, apply, targetId])
  return useMemo(() => {
    const here = stateOf(targetId)
    return {
      ...calls,
      connections: here.connections ?? NONE,
      connectionsError: here.error,
      chatgptSharing: here.chatgptSharing,
      connectionsState: (deviceId = null) => stateOf(deviceId ?? targetId),
    }
  }, [calls, stateOf, targetId])
}
