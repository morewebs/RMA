import { useCallback, useState } from 'react'
import DeleteChatModal from './DeleteChatModal.jsx'
import { requestApp } from './app-requests.js'
import { errorCopy } from './error-copy.js'
import { useConsole } from './state/console.jsx'
import { descendantsOf } from './team.js'

/**
 * Deleting a chat, for every place that offers it. A lead's question comes
 * from LeadWorkersModal, which names its workers; any other chat is asked
 * about here. Whatever showed the chat lets go of it once it is gone. The
 * place renders `modal` once.
 *
 * A chat here is { id, title, harness, status, executor }.
 */
export function useDeleteChat() {
  const { deleteChat, sessions } = useConsole()
  const [asking, setAsking] = useState(null)

  const remove = useCallback(async (id) => {
    if (await deleteChat(id)) requestApp('leave-chat', { chatId: id })
  }, [deleteChat])

  const ask = (chat) => {
    if (descendantsOf(sessions, chat.id).length === 0) setAsking({ chat })
    else remove(chat.id).catch((err) => setAsking({ chat, failure: errorCopy(err) }))
  }

  const modal = asking && (
    <DeleteChatModal chat={asking.chat} failure={asking.failure} onDelete={() => remove(asking.chat.id)} onClose={() => setAsking(null)} />
  )
  return { ask, modal }
}
