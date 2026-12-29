// What Files remembers on this device: the folder each machine was left at,
// the ones visited last, favourites, and how lists are shown. It belongs to
// one account, and goes when that account signs out.

const KEY = 'openremote-files'
const RECENT = 8
export const VIEW = Object.freeze({ by: 'name', down: false, hidden: false, look: 'auto' })

const strings = (list) => (Array.isArray(list) ? list.filter((each) => typeof each === 'string') : [])

export function createFilesMemory(storage) {
  const listeners = new Set()
  const load = () => {
    try {
      const kept = JSON.parse(storage().getItem(KEY))
      return kept && typeof kept === 'object' && kept.machines && typeof kept.machines === 'object' ? kept : null
    } catch { return null }
  }
  const own = (account) => {
    const kept = load()
    return kept && (kept.account ?? null) === (account ?? null) ? kept : { account: account ?? null, view: VIEW, machines: {} }
  }
  const store = (kept) => {
    try { storage().setItem(KEY, JSON.stringify(kept)) } catch { /* storage unavailable */ }
    for (const listener of listeners) listener()
  }
  const machineOf = (kept, machine) => {
    const at = kept.machines[machine] ?? {}
    return { last: typeof at.last === 'string' ? at.last : null, recent: strings(at.recent), favourites: strings(at.favourites) }
  }
  const change = (account, machine, act) => {
    const kept = own(account)
    store({ ...kept, machines: { ...kept.machines, [machine]: act(machineOf(kept, machine)) } })
  }
  return {
    of: (account, machine) => machineOf(own(account), machine),
    view: (account) => ({ ...VIEW, ...own(account).view }),
    setView(account, patch) {
      const kept = own(account)
      store({ ...kept, view: { ...VIEW, ...kept.view, ...patch } })
    },
    /** `path` was opened. */
    visit: (account, machine, path) => change(account, machine, (at) => ({ ...at, last: path, recent: [path, ...at.recent.filter((each) => each !== path)].slice(0, RECENT) })),
    /** `path` is not there any more. */
    lose: (account, machine, path) => change(account, machine, (at) => ({ ...at, last: at.last === path ? null : at.last, recent: at.recent.filter((each) => each !== path) })),
    favour: (account, machine, path, on) => change(account, machine, (at) => ({ ...at, favourites: on ? [...at.favourites.filter((each) => each !== path), path] : at.favourites.filter((each) => each !== path) })),
    forget() {
      try { storage().removeItem(KEY) } catch { /* storage unavailable */ }
      for (const listener of listeners) listener()
    },
    subscribe(listener) {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
    raw() {
      try { return storage().getItem(KEY) } catch { return null }
    },
  }
}

export const filesMemory = createFilesMemory(() => globalThis.localStorage)

const left = new Map()
/** The folder and the file a chat's files were left at, until the window closes. */
export function leftAt(chat) {
  if (!left.has(chat)) left.set(chat, { path: null, open: null })
  return left.get(chat)
}
export const forgetLeft = () => left.clear()
