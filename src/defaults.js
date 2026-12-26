// What new chats start with (new-chat-start.js), in the shape a new bot reads.

import { loadStart, resolveStart } from './new-chat-start.js'
import { loadPresets } from './presets.js'

/** The App to start on, its model and its effort. No permission: a bot has its own. */
export function loadDefaults(apps = null) {
  const { harness, model, source, effort } = resolveStart({ start: loadStart(), setups: loadPresets(), apps })
  return {
    harness,
    // A model of the person's own server means nothing without that server.
    model: source ? null : model,
    efforts: harness && effort && !source ? { [harness]: effort } : {},
  }
}
