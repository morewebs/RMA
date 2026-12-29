// The folders a new chat can start in. Pure.

import { samePath } from '../../settings.js'

export const MAX_PROJECTS = 10

// A root ("/", "C:\") or a home folder is where everything lives, not a project.
const NOT_A_PROJECT = /^(\/|[a-z]:[\\/]?|\/root|\/(home|users)\/[^/]+|[a-z]:[\\/]users[\\/][^\\/]+)$/i
const ABSOLUTE = /^(\/|[a-z]:[\\/]|\\\\)/i
const trimmed = (path) => String(path ?? '').trim().replace(/(?<=[^\\/:])[\\/]+$/, '')

/**
 * A place is a folder and the Machine it is on, null for this one. Its key is
 * what the menu and the last choice name it by: the path alone on this Machine.
 */
export const placeKey = (place) => (!place ? null : place.machine ? JSON.stringify([place.machine, place.path]) : place.path)
export function placeOf(key) {
  if (!key?.startsWith('[')) return key ? { path: key, machine: null } : null
  try {
    const [machine, path] = JSON.parse(key)
    return typeof machine === 'string' && typeof path === 'string' ? { path, machine } : null
  } catch { return null }
}

/**
 * Last used first, then the folders of chats newest first, then the rest.
 * `machines` are the account's other Machines, null while they are not known
 * yet. A folder on one that cannot start a chat now is left out, except the
 * last one used: another in its place would start the chat somewhere else.
 */
export function recentPlaces({ last = null, sessions = [], recents = [], projects = [], machines = [] } = {}) {
  const there = (id) => machines?.find((machine) => machine.id === id)
  const here = (path) => ({ path, machine: null })
  const chats = [...sessions].sort((a, b) => (b.updated_at ?? 0) - (a.updated_at ?? 0))
    .map((s) => ({ path: s.workspace, machine: s.executor ?? null }))
  const found = []
  for (const place of [last, ...chats, ...recents.map(here), ...projects.flatMap((p) => p.folders ?? []).map(here)]) {
    const path = trimmed(place?.path)
    const machine = place?.machine ?? null
    if (!ABSOLUTE.test(path) || NOT_A_PROJECT.test(path)) continue
    if (machine && !(place === last ? !machines || there(machine) : there(machine) && there(machine).online !== false)) continue
    if (!found.some((other) => other.machine === machine && samePath(other.path, path))) found.push({ path, machine })
  }
  return found.slice(0, MAX_PROJECTS)
}

export const projectName = (path) => path.split(/[\\/]/).filter(Boolean).pop() ?? path

/**
 * A folder menu's rows, each naming its Machine when that is another one.
 * `veiled` and the path's own line are what Privacy mode blurs.
 */
export const folderItems = (places, machines = []) => places.map((place) => {
  const machine = place.machine && machines.find(({ id }) => id === place.machine)?.name
  return { id: placeKey(place), name: projectName(place.path), veiled: true, path: machine ? `${machine}  ${place.path}` : place.path }
})
