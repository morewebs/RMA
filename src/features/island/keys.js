// The keys the open island answers. They arrive only while it has the
// keyboard: after the open-island shortcut, or while an answer is being typed.

import { actionForCombo, comboFromEvent, islandBindings } from '../../shortcuts.js'

export function islandKeyAction(event, { open, view = null, requestWaiting = false, pinned = false, inTextField = false, sending = false, overrides = {}, mac = false }) {
  if (!open) return null
  if (event.key === 'Escape') {
    if (requestWaiting) return { kind: 'foldForLater' }
    return pinned ? null : { kind: 'collapse' }
  }
  const combo = comboFromEvent(event, mac)
  const id = combo && actionForCombo(islandBindings(overrides, mac), combo)
  if (!id) return null
  if (id === 'island-next-slot' || id === 'island-prev-slot') {
    // Ctrl with an arrow moves by word in a field.
    return inTextField ? null : { kind: 'cycle', delta: id === 'island-next-slot' ? 1 : -1 }
  }
  if (id === 'island-changes') return view === 'overview' || view === 'changes' ? { kind: 'changes' } : null
  if (id === 'island-settings') return { kind: 'settings' }
  // Only on the new chat card, where it clears it, and not while one is on its way.
  if (id === 'island-new-chat') return view === 'new' && !sending ? { kind: 'newChat' } : null
  if (id === 'island-pin') return requestWaiting ? null : { kind: 'pin' }
  const slot = /^island-slot-([1-9])$/.exec(id)
  return slot ? { kind: 'slot', number: Number(slot[1]) } : null
}

/**
 * The webview's own print, find, save and reload keys: none of them has any
 * place in the island, and a reload would drop a waiting card.
 */
export function isEngineKey(event) {
  if (['F3', 'F5', 'F7'].includes(event.key)) return true
  return Boolean(event.ctrlKey || event.metaKey) && !event.altKey
    && /^Key[FGJOPRSU]$/.test(event.code ?? '')
}
