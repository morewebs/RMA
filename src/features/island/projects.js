// The folders a new chat can start in. Pure.

import { samePath } from '../../settings.js'

export const MAX_PROJECTS = 10

// A root ("/", "C:\") or a home folder is where everything lives, not a project.
const NOT_A_PROJECT = /^(\/|[a-z]:[\\/]?|\/root|\/(home|users)\/[^/]+|[a-z]:[\\/]users[\\/][^\\/]+)$/i
const ABSOLUTE = /^(\/|[a-z]:[\\/]|\\\\)/i
const trimmed = (path) => String(path ?? '').trim().replace(/(?<=[^\\/:])[\\/]+$/, '')

/** Last used first, then this Machine's chat folders newest first, then the rest. */
export function recentProjects({ last = null, sessions = [], recents = [], projects = [] } = {}) {
  const chats = sessions.filter((s) => !s.executor).sort((a, b) => (b.updated_at ?? 0) - (a.updated_at ?? 0))
  const found = []
  for (const raw of [last, ...chats.map((s) => s.workspace), ...recents, ...projects.flatMap((p) => p.folders ?? [])]) {
    const path = trimmed(raw)
    if (!ABSOLUTE.test(path) || NOT_A_PROJECT.test(path)) continue
    if (!found.some((other) => samePath(other, path))) found.push(path)
  }
  return found.slice(0, MAX_PROJECTS)
}

export const projectName = (path) => path.split(/[\\/]/).filter(Boolean).pop() ?? path

/** A folder menu's rows. `veiled` and the path's own line are what Privacy mode blurs. */
export const folderItems = (folders) => folders.map((path) => ({ id: path, name: projectName(path), veiled: true, path }))
