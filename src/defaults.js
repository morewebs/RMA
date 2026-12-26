// What new chats start with (new-chat-start.js), in the shape a new bot
// and a new automation read.

import { carryPermission, loadPermission } from './last-permission.js'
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

/** What new chats start with now, to give to startRule. */
export const newChatStart = () => ({ start: loadStart(), setups: loadPresets(), permissions: loadPermission() })

/**
 * What a new automation starts with: what New chat would, and what its draft
 * already says. `apps` are the App rows it can run on, `models` is
 * `{ app, rows }` once that App's list has answered. A model belongs to its
 * App, so a draft for another App, or one read off a chat, gets none.
 */
export function startRule(draft, newChats, apps, models = null) {
  const starts = resolveStart({ ...newChats, apps, models })
  const harness = draft?.harness ?? starts.harness ?? apps[0]?.id ?? null
  const same = harness !== null && harness === starts.harness && !draft?.fromChat
  // An automation cannot name a model server, and its model means nothing without it.
  const listed = same && !draft?.model && !starts.source
  return {
    harness,
    accountId: draft?.app_account_id ?? (listed ? starts.appAccountId : null) ?? null,
    model: draft?.model ?? (listed ? starts.model : null),
    effort: draft?.effort ?? (listed ? starts.effort : null),
    permission: draft?.permission_mode
      ?? (same ? starts.permission : carryPermission(newChats.permissions, apps.find(({ id }) => id === harness))),
  }
}
