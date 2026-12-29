import { useEffect, useRef, useSyncExternalStore } from 'react'
import { chatAccess, signedIn } from './cloud.js'
import { isHosted } from './composer-cursor.js'
import { useConsole } from './state/console.jsx'
import { tellUnsent } from './unsent-notice.js'
import { createWaitingSender, waitingMessages } from './waiting-messages.js'

/** The messages of one chat that wait for its machine, oldest first. */
export function useWaitingFor(chat, account) {
  const read = () => waitingMessages.of(chat, account)
  return useSyncExternalStore(waitingMessages.subscribe, read, read)
}

/** Sends what waits as machines come back. For the shell, which is always there. */
export function useWaitingMessages() {
  const { cloud, devices, thisDevice, sessions, chats, queueMessage } = useConsole()
  const waiting = useSyncExternalStore(waitingMessages.subscribe, waitingMessages.all, waitingMessages.all)
  const sender = useRef(null)
  const signedOut = Boolean(cloud?.state) && !signedIn(cloud)
  useEffect(() => { if (signedOut) waitingMessages.forget() }, [signedOut])
  useEffect(() => {
    sender.current = createWaitingSender({ waiting: waitingMessages })
    return () => sender.current.end()
  }, [])
  useEffect(() => {
    if (!signedIn(cloud)) return
    sender.current.run({
      reach: (row) => {
        const chat = (sessions ?? []).find(({ id }) => id === row.chat) ?? chats?.[row.chat]
        return Boolean(chat) && row.account === cloud.account?.id && ['remote', 'here'].includes(chatAccess(chat, devices, thisDevice, cloud))
      },
      // The chat's own queue wakes its App, and runs the message at once when nothing else does.
      deliver: (row) => queueMessage(row.chat, row.text, row.pointed, [], { requestId: row.id }),
      failed: (row, why) => { if (!isHosted(row.chat)) tellUnsent(row.chat, why) },
    })
  }, [waiting, cloud, devices, thisDevice, sessions, chats, queueMessage])
}
