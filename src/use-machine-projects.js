import { useEffect, useMemo, useRef, useState } from 'react'
import { createMachineProjects } from './machine-projects.js'
import { forgetFiles } from './features/files/forget.js'
import { forgetTerminals } from './features/terminal/kept.js'
import { lastMachine } from './last-machine.js'

const kept = createMachineProjects(() => globalThis.localStorage)

// Where nothing may be kept, what was answered lasts as long as the page.
const page = new Map()
const seen = createMachineProjects(() => ({
  getItem: (key) => page.get(key) ?? null,
  setItem: (key, value) => page.set(key, value),
  removeItem: (key) => page.delete(key),
}))

/** The account that was here last and its computers: `{ account, machines }`, or null. */
export const lastMachines = kept.last

/** The projects `id` answered last, or null when it has not answered. */
export const lastProjectsOf = (account, id) => seen.read(account)[id] ?? kept.read(account)[id] ?? null

/** A project was added to or removed from another computer: read its list again. */
export const machineProjectsChanged = kept.changed

/**
 * Each computer of the account with the projects it holds. Each is asked on
 * its own, so a slow one cannot stall the others. Until one answers, `projects`
 * is what it answered last (`remember`), so a list that was on screen before is
 * on screen at once.
 *
 * `accountId` is null while there is no account to ask for, and `signedOut`
 * says that is because it was left: what was kept goes with it. `own` is the
 * computer whose projects the console has itself: `{ id, projects }`, with no
 * projects while it has not said.
 */
export function useMachineProjects({ api, machines, accountId, enabled, own = null, signedOut = false, remember = false }) {
  const store = remember ? kept : seen
  const scope = useMemo(() => ({ api, accountId }), [api, accountId])
  const [snapshot, setSnapshot] = useState(null)
  const watchers = useRef(new Map())
  const refreshers = useRef(new Map())
  // `scope`: another computer's console starts from what was seen in the last one.
  const known = useMemo(() => (scope.accountId ? store.read(scope.accountId) : {}), [store, scope])
  const present = useRef(null)
  present.current = { ids: [own?.id, ...machines.map((machine) => machine.id)], names: Object.fromEntries(machines.map(({ id, name }) => [id, name])) }
  const ownId = own?.id ?? null
  const ownProjects = own?.projects ?? null
  useEffect(() => {
    if (accountId && ownId && ownProjects && machines.length) store.write(accountId, ownId, ownProjects, present.current.ids)
  }, [store, accountId, ownId, ownProjects, machines])

  useEffect(() => {
    if (!signedOut) return
    kept.forget()
    seen.forget()
    forgetFiles()
    forgetTerminals()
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
        if (projects) store.write(accountId, id, projects, present.current.ids, present.current.names)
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
  }, [scope, api, accountId, enabled, machines, store])

  return useMemo(() => {
    const catalogs = snapshot?.scope === scope ? snapshot.catalogs : null
    return machines.map(machine => {
      const catalog = catalogs?.get(machine.id)
      return { ...machine, ...catalog, projects: catalog?.projects ?? known[machine.id] }
    })
  }, [scope, snapshot, machines, known])
}
