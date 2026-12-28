// The App's guess at the next message (`prompt.suggested`), offered in the
// chat's empty message box. RMA never sends it. Pure: tested without a DOM.

/// The guess to offer now, or null. `app` is the App's row on the computer that
/// runs the chat: its switch hides a guess that was already made.
export function offeredSuggestion({ suggestion, dismissed = null, app = null, text, attachments = 0, queued = 0, busy = false, writable = true }) {
  if (!suggestion || suggestion.id === dismissed || app?.prompt_suggestions === false) return null
  if (text || attachments > 0 || queued > 0 || busy || !writable) return null
  return suggestion
}

/// What a key does while a guess is offered: 'use', 'dismiss' or null. Shift+Tab
/// still leaves the box, and an input method keeps its keys.
export function suggestionKey(event) {
  if (event.shiftKey || event.ctrlKey || event.metaKey || event.altKey || event.isComposing) return null
  if (event.key === 'Tab') return 'use'
  if (event.key === 'Escape') return 'dismiss'
  return null
}
