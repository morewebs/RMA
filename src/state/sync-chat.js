import { isNativeChatId } from './native-chats.js'
import { continueChat } from './outside-chat.js'

// An unopened App history has no RMA session yet. Ask the daemon to use
// the App's logged settings, without overriding any of the user's choices.
// Keep that session locally even if Cloud fails, so it can be retried.
export async function syncLocalChat(api, id, takeNewChat) {
  if (!isNativeChatId(id)) return api.syncSession(id)
  const session = await continueChat(api, id.slice('native-'.length), {})
  takeNewChat(session)
  return api.syncSession(session.id)
}
