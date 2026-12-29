// Opens the chat a moved one goes on in. It may be seconds old, on a machine
// this console hears from a moment later.

import { requestApp } from './app-requests.js'
import { composerDrafts } from './composer-drafts.js'
import { composerChatId } from './composer-scope.js'

const TRIES = 5
const APART_MS = 1200

/** What was written in a chat and not sent. */
const unsentIn = (chat) => {
  const key = composerDrafts.keys().find((each) => composerChatId(each) === chat)
  return (key && composerDrafts.read(key)) || undefined
}

/**
 * `to` is `{ device, chat }`, `api` the client of that device and `known` its
 * row if the list has it. `from` is the chat it was, whose unsent words go along.
 * Answers whether it opened.
 */
export async function openMoved(to, { api, known = null, from = null }) {
  let session = known
  for (let tries = TRIES; !session && tries > 0; tries -= 1) {
    try {
      session = await api.session(to.chat)
    } catch (error) {
      if (error?.status === 404 || tries === 1) return false
      await new Promise((resolve) => setTimeout(resolve, APART_MS))
    }
  }
  if (!session) return false
  requestApp('open-chat', { chatId: to.chat, session: { ...session, executor: session.executor ?? to.device }, draft: from ? unsentIn(from) : undefined })
  return true
}
