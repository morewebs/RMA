// Machines whose RMA is too old to have files. Asked when a copy to one could
// be chosen, and again after a while: it may have been updated.

import { tooOld } from './client.js'
import { createSlot } from './slot.js'

const AGAIN_MS = 60_000
const asked = new Map()
export const oldMachines = createSlot(new Set())

export function lookForOld(machines, clientOf) {
  for (const { id, key, online } of machines) {
    if (!online || Date.now() - (asked.get(key) ?? 0) < AGAIN_MS) continue
    asked.set(key, Date.now())
    const say = (old) => {
      const now = oldMachines.get()
      if (now.has(key) === old) return
      const next = new Set(now)
      if (old) next.add(key)
      else next.delete(key)
      oldMachines.set(next)
    }
    clientOf(id).places().then(() => say(false), (error) => { if (tooOld(error)) say(true) })
  }
}
