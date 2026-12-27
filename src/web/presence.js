// What the relay says about the account's other devices, as it happens. The
// device list is otherwise only read on a slow timer, so without this a
// computer that dropped out for a second reads as offline long after it is back.

import { CLOSE_REPLACED, CLOSE_REVOKED, CLOSE_ROTATED } from '../peer/relay.js'

// Closed on purpose by the relay. Another tab of this browser takes the seat
// with REPLACED, and taking it straight back would make the two tabs fight.
const FINAL = new Set([CLOSE_REPLACED, CLOSE_REVOKED, CLOSE_ROTATED])

/// Whether an event means the device list on screen is out of date. The relay
/// names every online device each time the socket opens, so only a difference
/// counts.
export function outdates(devices, event) {
  if (event?.type === 'devices_changed') return true
  if (event?.type !== 'presence') return false
  const row = (devices ?? []).find((device) => device?.id === event.id)
  return Boolean(row) && Boolean(row.online) !== event.online
}

/// Passes the link's events on, and knows when its socket was lost. A socket
/// opens again by itself only when a request needs it, and with every computer
/// offline there are no requests, so `keepOpen` asks for it.
export function createPresence() {
  const listeners = new Set()
  let lost = false
  return {
    events(event) {
      if (event.type === 'closed') lost = !FINAL.has(event.code)
      for (const listener of [...listeners]) listener(event)
    },
    subscribe(listener) {
      listeners.add(listener)
      return () => { listeners.delete(listener) }
    },
    async keepOpen(connect) {
      if (!lost) return
      lost = false
      try {
        await connect()
      } catch {
        lost = true
      }
    },
  }
}
