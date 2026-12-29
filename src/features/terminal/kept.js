// What the console keeps about terminals: the ones of each machine while the
// window is open, the tab that was in front, and the size of the letters.

import { createTerminals } from './terminals.js'

const KEY = 'openremote-terminal'
const SMALLEST = 9
const LARGEST = 24

const machines = new Map()
/** The terminals of a machine, shared by the page and the chats beside it. */
export function terminalsOf(machine, client) {
  if (!machines.has(machine)) machines.set(machine, createTerminals({ client }))
  const terminals = machines.get(machine)
  terminals.use(client)
  return terminals
}

const front = new Map()
export const frontOf = (place) => front.get(place) ?? null
export const setFront = (place, key) => { front.set(place, key) }

export const fitting = (size) => Math.round(Math.max(SMALLEST, Math.min(LARGEST, size)))
export function letterSize(usual) {
  try {
    const kept = JSON.parse(globalThis.localStorage.getItem(KEY))?.size
    return Number.isFinite(kept) ? fitting(kept) : usual
  } catch { return usual }
}
export function keepLetterSize(size) {
  try { globalThis.localStorage.setItem(KEY, JSON.stringify({ size: fitting(size) })) } catch { /* storage unavailable */ }
}

/** They belong to the account that signs out. */
export function forgetTerminals() {
  for (const terminals of machines.values()) terminals.forget()
  machines.clear()
  front.clear()
}

if (typeof window !== 'undefined') window.addEventListener('pagehide', () => { for (const terminals of machines.values()) terminals.settle() })
