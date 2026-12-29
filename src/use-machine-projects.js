import { useEffect, useMemo, useRef, useState } from 'react'
import { createMachineProjects } from './machine-projects.js'
import { lastMachine } from './last-machine.js'

const kept = createMachineProjects(() => globalThis.localStorage)

/** A project was added to or removed from another computer: read its list again. */
export const machineProjectsChanged = kept.changed

/**
 * Each computer of the account with the projects it holds. Each is asked on
 * its own, so a slow one cannot stall the others. Until one answers, `projects`
 * is what it answered last (`remember`), so a list that was on screen before is
 * on screen at once.
 *
 * `accountId` is null while there is no account to ask for, and `signedOut`
 * says that is because it was left: what was kept goes with it.
 */
export function useMachineProjects({ api, machines, accountId, enabled, signedOut = false, remember = false }) {
  const scope = useMemo(() => ({ api, accountId }), [api, accountId])
  const [snapshot, setSnapshot] = useState(null)
  const watchers = useRef(new Map())
  const refreshers = useRef(new Map())
  const known = useMemo(() => (remember && accountId ? kept.read(accountId) : {}), [remember, accountId])
  const present = useRef([])
  present.current = machines.map((machine) => machine.id)

  useEffect(() => {
    if (!signedOut) return
    kept.forget()
    lastMachine.remember(null)
  }, [signedOut])

  useEffect(() => {
    const running = watchers.current
    const triggers = refreshers.current
    return () => {
      for (const stop of running.values()) stop()
      running.clear()
      triggers.clear()
    }
  }, [scope])

  useEffect(() => kept.onChanged((id) => refreshers.current.get(id)?.()), [])

  useEffect(() => {
    const online = new Set(enabled && accountId ? machines.filter(machine => machine.online).map(machine => machine.id) : [])
    const running = watchers.current
    const triggers = refreshers.current
    for (const [id, stop] of running) {
      if (online.has(id)) continue
      stop()
      running.delete(id)
      triggers.delete(id)
    }
    for (const id of online) {
      if (running.has(id)) continue
      const stop = new AbortController()
      const { signal } = stop
      const peer = api.device(id)
      let timer
      async function read() {
        clearTimeout(timer)
        let projects
        try {
          const rows = await peer.projects({ signal })
          projects = Array.isArray(rows) ? rows : []
        } catch {
          // Keep this computer's last good list, but ask again sooner.
        }
        if (signal.aborted) return
        if (projects && remember) kept.write(accountId, id, projects, present.current)
        setSnapshot(previous => {
          if (signal.aborted) return previous
          const catalogs = new Map(previous?.scope === scope ? previous.catalogs : [])
          catalogs.set(id, { projects: projects ?? catalogs.get(id)?.projects, failed: !projects })
          return { scope, catalogs }
        })
        // Forty computers are not asked four times a second.
        timer = setTimeout(read, projects ? Math.max(10_000, running.size * 1500) : 2500)
      }
      triggers.set(id, () => {
        clearTimeout(timer)
        void read()
      })
      running.set(id, () => {
        stop.abort()
        clearTimeout(timer)
      })
      void read()
    }
  }, [scope, api, accountId, enabled, machines, remember])

  return useMemo(() => {
    const catalogs = snapshot?.scope === scope ? snapshot.catalogs : null
    return machines.map(machine => {
      const catalog = catalogs?.get(machine.id)
      return { ...machine, ...catalog, projects: catalog?.projects ?? known[machine.id] }
    })
  }, [scope, snapshot, machines, known])
}
