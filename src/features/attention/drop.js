// Files dropped on a chat: they join that chat's composer and the chat opens.
// Nothing is sent. Another surface with chats calls the same function.

/**
 * `take(key, files, options)` is document-input.js's takeFiles, which holds
 * the limits and reads pictures and documents alike.
 */
export function dropIntoChat(chat, files, { take, open, images = true, onError = () => {} }) {
  const list = [...(files ?? [])]
  if (!list.length) return false
  const taken = take(chat.id, list, { images, onError })
  open(chat.id)
  taken?.catch?.((error) => onError(error.message ?? String(error)))
  return true
}
