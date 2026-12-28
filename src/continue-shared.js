// Carrying on with a teammate's chat in one of your own: on a computer of
// yours, with your own App sign-in, and the model you used last there.

import { newChatStart, startRule } from './defaults.js'
import { newestThatFit, saidInShared, wholeShared } from './state/shared-chat.js'

/** The App the new chat runs: the shared chat's own when that computer has it, else the one used last. */
export function appFor(shared, apps, newChats = newChatStart()) {
  const ready = apps.filter((app) => app.available !== false)
  const last = startRule({}, newChats, ready).harness
  const pick = (id) => ready.find((app) => app.id === id)
  return pick(shared) ?? pick(last) ?? ready[0] ?? null
}

/** Makes the chat, stopped, with everything that was said. Answers `{ session }`, or `{ refused }`: why it cannot, in words. */
export async function continueShared({ ask, row, live, api, apps, synced, signal, newChats = newChatStart() }) {
  const app = appFor(live.app ?? row.app, apps, newChats)
  if (!app) return { refused: 'No App is set up on that computer yet. Set one up in Settings, then try again.' }
  const events = await wholeShared(ask, live, signal)
  const messages = newestThatFit(saidInShared(events))
  if (!messages.length) return { refused: 'There is nothing in this chat to continue yet.' }
  const { harness, model, effort, permission } = startRule({ harness: app.id }, newChats, apps)
  const session = await api.call('POST', '/sessions/from-shared', {
    harness, model, effort, permission_mode: permission, synced, title: live.title ?? row.title,
    from: row.mine ? null : row.email, messages,
  }, { timeoutMs: 120_000 })
  return { session }
}
