import { useContext, useEffect, useState } from 'react'
import ShareChatModal from './ShareChatModal.jsx'
import { chatAccess, deviceName } from './cloud.js'
import { handWords, mayShare, onSharedChatsChanged, readShare } from './share-chat.js'
import { useConsole } from './state/console.jsx'
import { TeamsContext } from './use-team.js'

/**
 * Sharing chats with a team, for every place that offers it. The place renders
 * `modal` once; `onNote` is its status line, when it has one.
 *
 * A chat here is { id, title, executor, harness }.
 */
export function useShareChat({ onNote } = {}) {
  const teams = useContext(TeamsContext)
  const { apiFor, devices, thisDevice, cloud } = useConsole()
  const [asking, setAsking] = useState(null)
  const apiOf = (chat) => apiFor(chat.executor && chat.executor !== thisDevice ? chat.executor : null)
  const whereOf = (chat) => (chat.executor && chat.executor !== thisDevice ? deviceName(devices, chat.executor) : 'this computer')
  const allowed = (chat, own = true) => mayShare({ teams, own, access: chatAccess(chat, devices, thisDevice, cloud) })
  const modal = asking && teams && (
    <ShareChatModal chat={asking.chat} api={apiOf(asking.chat)} where={whereOf(asking.chat)} teams={teams} asked={asking.team}
      onDone={(team, hands) => {
        asking.onDone?.(team)
        onNote?.(!team ? 'Not shared any more.' : `Shared with ${team.name}.${hands?.length ? ` ${handWords(hands)} can reply.` : ''}`)
      }}
      onClose={() => setAsking(null)} />
  )
  return {
    ask: (chat, { team = null, onDone = null } = {}) => setAsking({ chat, team, onDone }),
    allowed,
    modal,
  }
}

/** The team an open chat is shared with, or null while nobody but its person reads it. */
export function useChatShare(chat, allowed) {
  const { apiFor, thisDevice } = useConsole()
  const teams = useContext(TeamsContext)
  const [share, setShare] = useState(null)
  const remote = chat.executor && chat.executor !== thisDevice ? chat.executor : null
  const wanted = allowed && teams?.teams?.length !== 0
  useEffect(() => {
    if (!wanted) {
      setShare(null)
      return undefined
    }
    const controller = new AbortController()
    const { signal } = controller
    const read = () => {
      if (document.visibilityState === 'hidden') return
      readShare(apiFor(remote), chat.id, { signal }).then((now) => {
        if (!signal.aborted) setShare((old) => (JSON.stringify(old) === JSON.stringify(now) ? old : now))
      }).catch(() => { /* An older RMA there shares nothing. */ })
    }
    read()
    const stop = onSharedChatsChanged(read)
    document.addEventListener('visibilitychange', read)
    return () => {
      controller.abort()
      stop()
      document.removeEventListener('visibilitychange', read)
    }
  }, [apiFor, remote, chat.id, wanted])
  return wanted ? share : null
}
