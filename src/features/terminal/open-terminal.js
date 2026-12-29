// How the rest of the app opens a terminal: on its page, on a machine and in a
// folder. A chat has its own beside it.

import { requestApp } from '../../app-requests.js'

let wanted = null
const taken = new WeakSet()
let seq = 0
const waiting = new Set()

/** Without a folder the page shows what is open there. `machine` null is this computer. */
export function openTerminal({ machine = null, folder = null } = {}) {
  seq += 1
  wanted = { seq, machine, folder }
  requestApp('terminal', { machine })
  for (const listener of waiting) listener()
}

export const wantedTerminal = () => wanted
/** Given once: a folder that was asked for does not open again on the next visit. */
export function takeTerminal(asked) {
  if (!asked || taken.has(asked)) return null
  taken.add(asked)
  if (wanted === asked) wanted = null
  return asked
}
export function onWanted(listener) {
  waiting.add(listener)
  return () => waiting.delete(listener)
}

const beside = new Set()
/** Opens one beside a chat that is on screen. False when that chat shows none. */
export const openTerminalOf = (chatId, folder) => [...beside].some((listener) => listener(chatId, folder))
export function onChatTerminal(listener) {
  beside.add(listener)
  return () => beside.delete(listener)
}
