// The keys the open island answers in this build: Esc and Ctrl+P (Cmd+P on a
// Mac). They arrive only when the island has the keyboard.

export function islandKeyAction(event, { open, requestWaiting = false, pinned = false, mac = false }) {
  if (!open) return null
  if (event.key === 'Escape') {
    if (requestWaiting) return 'foldForLater'
    return pinned ? null : 'collapse'
  }
  const command = mac ? event.metaKey : event.ctrlKey
  const other = mac ? event.ctrlKey : event.metaKey
  if (!command || other || event.altKey || event.shiftKey) return null
  return event.key?.toLowerCase() === 'p' && !requestWaiting ? 'pin' : null
}
