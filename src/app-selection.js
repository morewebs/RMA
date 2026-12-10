export function appSwitchAvailability({ reachable, supported, busy, queued }) {
  if (!reachable) return { allowed: false, note: 'Reconnect to the computer running this chat to switch Apps.' }
  if (!supported) return { allowed: false, note: 'Update RMA on the computer running this chat to switch Apps.' }
  if (busy) return { allowed: false, note: 'Finish the current turn or stop it before switching Apps.' }
  return {
    allowed: true,
    note: 'Stay in this chat. Your next message shares earlier messages with the new App.'
      + (queued ? ' Queued messages will stay paused.' : ''),
  }
}

export function carryAppDraft(waiting, incoming) {
  if (!incoming || waiting === incoming) return waiting
  return waiting ? `${waiting}\n\n${incoming}` : incoming
}
