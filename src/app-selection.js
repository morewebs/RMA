/// `working`: a reply is running. `keeps`: the computer can hold a pick until
/// that reply ends.
export function appSwitchAvailability({ reachable, supported, busy, working, keeps, queued }) {
  if (!reachable) return { allowed: false, note: 'Reconnect to the computer running this chat to switch Apps.' }
  if (!supported) return { allowed: false, note: 'Update RMA on the computer running this chat to switch Apps.' }
  if (busy) return { allowed: false, note: 'The last change is still going through. Try again in a moment.' }
  if (working && !keeps) return { allowed: false, note: 'Update RMA on the computer running this chat to switch Apps during a reply.' }
  return {
    allowed: true,
    note: working
      ? 'This reply finishes first. Your next message goes to the App you pick, with the earlier ones.'
      : 'Stay in this chat. Your next message shares earlier messages with the new App.'
        + (queued ? ' Queued messages will stay paused.' : ''),
  }
}

export function carryAppDraft(waiting, incoming) {
  if (!incoming || waiting === incoming) return waiting
  return waiting ? `${waiting}\n\n${incoming}` : incoming
}
