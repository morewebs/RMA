// Which waiting chats already have a place on screen in the sidebar's "Needs
// you" bar. The title bar counts the others, so a request is always shown
// once and never lost with its card.

import { signalRows } from './signals.js'

let docked = Object.freeze([])
const listeners = new Set()

export const dockedChats = {
  read: () => docked,
  subscribe(fn) {
    listeners.add(fn)
    return () => listeners.delete(fn)
  },
  set(ids) {
    if (ids.length === docked.length && ids.every((id, at) => id === docked[at])) return
    docked = Object.freeze([...ids])
    for (const fn of [...listeners]) fn()
  },
}

/** Chats that wait for an answer and are neither in view nor in the bar, longest waiting first. */
export function waitingElsewhere(source, { visible = [], docked: shown = [] } = {}) {
  const here = new Set([...visible, ...shown])
  return signalRows(source)
    .filter((row) => row.attention && !row.offline && !row.archived && !here.has(row.id))
    .sort((a, b) => (a.attention.since ?? 0) - (b.attention.since ?? 0) || String(a.id).localeCompare(String(b.id)))
}
