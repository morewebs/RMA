export function appSwitchAvailability({ reachable, supported, busy, working, queued }) {
  if (!reachable) return { allowed: false, note: 'Reconnect to the computer running this chat to switch Apps.' }
  if (!supported) return { allowed: false, note: 'Update RMA on the computer running this chat to switch Apps.' }
  if (busy) return { allowed: false, note: 'The last change is still going through. Try again in a moment.' }
  return {
    allowed: true,
    // The old App quits, and what it was writing ends there: the picker asks first.
    stops: Boolean(working),
    note: (working ? 'Switching stops this reply. Your' : 'Stay in this chat. Your')
      + ' next message shares earlier messages with the new App.'
      + (queued ? ' Queued messages will stay paused.' : ''),
  }
}

export function carryAppDraft(waiting, incoming) {
  if (!incoming || waiting === incoming) return waiting
  return waiting ? `${waiting}\n\n${incoming}` : incoming
}
