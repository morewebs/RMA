// The projects of the account's other computers: what each one answered last,
// kept on this device so the sidebar has them before a computer answers, and
// while it is away.

const KEY = 'openremote-machine-projects'

const row = (project) => project && typeof project.id === 'string' && Array.isArray(project.folders)
  ? { id: project.id, folders: project.folders.filter((folder) => typeof folder === 'string') } : null
const rows = (list) => (Array.isArray(list) ? list : []).map(row).filter(Boolean)

export function createMachineProjects(storage) {
  const listeners = new Set()
  const load = () => {
    try {
      const kept = JSON.parse(storage().getItem(KEY))
      return kept && typeof kept.account === 'string' && kept.machines && typeof kept.machines === 'object' ? kept : null
    } catch { return null }
  }
  return {
    /** What `account`'s computers answered last, by id. Another account's is never shown. */
    read(account) {
      const kept = load()
      if (kept?.account !== account) return {}
      return Object.fromEntries(Object.entries(kept.machines).map(([id, list]) => [id, rows(list)]))
    },
    /** `present` are the account's computers now: one that left it is let go. */
    write(account, id, list, present = [id]) {
      const kept = load()
      const machines = kept?.account === account ? kept.machines : {}
      const next = Object.fromEntries(Object.entries({ ...machines, [id]: rows(list) }).filter(([key]) => present.includes(key)))
      const text = JSON.stringify({ account, machines: next })
      if (kept && text === JSON.stringify(kept)) return
      try { storage().setItem(KEY, text) } catch { /* storage unavailable */ }
    },
    forget() {
      try { storage().removeItem(KEY) } catch { /* storage unavailable */ }
    },
    changed(id) {
      for (const listener of listeners) listener(id)
    },
    onChanged(listener) {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
  }
}

/**
 * Every project the sidebar shows: this computer's own as they are, then the
 * other computers', each with the computer that holds it. A project's id is its
 * own computer's; one that another computer uses too, and every one on a phone
 * (`keyed`), is told apart by both.
 */
export function accountProjects(own, catalogs, { keyed = false } = {}) {
  const taken = new Set((own ?? []).map((project) => project.id))
  const others = (catalogs ?? []).flatMap((catalog) => (catalog.projects ?? []).map((project) => {
    const id = keyed || taken.has(project.id) ? JSON.stringify([catalog.id, project.id]) : project.id
    taken.add(id)
    return { ...project, id, remoteProjectId: project.id, projectMachine: catalog.id }
  }))
  return [...(own ?? []), ...others]
}

/**
 * Projects under the computer that holds each, in the order they come. `null`
 * is this one. A list that is all on this computer needs no such headings, and
 * is answered as null.
 */
export function machineGroups(groups) {
  if (!groups.some(({ project }) => project.projectMachine)) return null
  const byMachine = new Map()
  for (const group of groups) {
    const machine = group.project.projectMachine ?? null
    if (!byMachine.has(machine)) byMachine.set(machine, [])
    byMachine.get(machine).push(group)
  }
  return [...byMachine].map(([machine, items]) => ({ machine, items }))
}

/** What a computer's heading adds to its name, or null while there is nothing to say. */
export function machineNote({ online = true, failed = false } = {}, connected = true) {
  if (!online) return 'Offline'
  return failed || !connected ? 'Reconnecting' : null
}
