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
    /** The account that was here last and its computers, for before it is known. */
    last() {
      const kept = load()
      if (!kept) return null
      const machines = Object.keys(kept.machines).flatMap((id) => (typeof kept.names?.[id] === 'string' ? [{ id, name: kept.names[id] }] : []))
      return { account: kept.account, machines }
    },
    /**
     * `present` are the account's computers now: one that left it is let go.
     * `names` are what they are called, by id.
     */
    write(account, id, list, present = [id], names = {}) {
      const kept = load()
      const own = kept?.account === account ? kept : null
      const here = (all) => Object.fromEntries(Object.entries(all).filter(([key]) => present.includes(key)))
      const text = JSON.stringify({ account, machines: here({ ...own?.machines, [id]: rows(list) }), names: here({ ...own?.names, ...names }) })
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
 * is this one. `machines` are the computers to list even when they hold none,
 * in their order. A list that is all on this computer needs no such headings,
 * and is answered as null.
 */
export function machineGroups(groups, machines = []) {
  const byMachine = new Map(machines.map((machine) => [machine, []]))
  if (![...byMachine.keys()].some(Boolean) && !groups.some(({ project }) => project.projectMachine)) return null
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
