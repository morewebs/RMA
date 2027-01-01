// The title bar covers requests outside the visible sidebar and chat panes.

import { signalRows } from './signals.js'

let inSidebar = Object.freeze([])
const listeners = new Set()

export const visibleRequests = {
  read: () => inSidebar,
  subscribe(fn) {
    listeners.add(fn)
    return () => listeners.delete(fn)
  },
  set(ids) {
    if (ids.length === inSidebar.length && ids.every((id, at) => id === inSidebar[at])) return
    inSidebar = Object.freeze([...ids])
    for (const fn of [...listeners]) fn()
  },
}

/** Chats that wait for an answer and are neither in view nor in the sidebar, longest waiting first. */
export function waitingElsewhere(source, { visible = [], inSidebar: shown = [] } = {}) {
  const here = new Set([...visible, ...shown])
  return signalRows(source)
    .filter((row) => row.attention && !row.offline && !row.archived && !here.has(row.id))
    .sort((a, b) => (a.attention.since ?? 0) - (b.attention.since ?? 0) || String(a.id).localeCompare(String(b.id)))
}
