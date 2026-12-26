// Each open chat's header owns that chat's menu. The rest of the app opens it
// here, by the chat's id, instead of building a second one.

const hosts = new Map()

export function hostChatMenu(chatId, host) {
  hosts.set(chatId, host)
  return () => {
    if (hosts.get(chatId) === host) hosts.delete(chatId)
  }
}

/**
 * Opens the chat's menu at a point (`x`, `y`) or a button (`anchor`), with the
 * caller's rows `before` and `after` it. Says whether that chat is open.
 */
export function openChatMenu(chatId, at) {
  const host = hosts.get(chatId)
  host?.open(at)
  return Boolean(host)
}

/** What an open chat can do right now, as `chatMenu` takes it. */
export const openChatActions = (chatId) => hosts.get(chatId)?.actions() ?? {}
