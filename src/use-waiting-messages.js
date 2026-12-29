import { useEffect, useRef, useSyncExternalStore } from 'react'
import { chatAccess, signedIn, signedOut } from './cloud.js'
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
  const { cloud, devices, thisDevice, sessions, chats, queueMessage, resumeChat } = useConsole()
  const waiting = useSyncExternalStore(waitingMessages.subscribe, waitingMessages.all, waitingMessages.all)
  const sender = useRef(null)
  const left = signedOut(cloud)
  useEffect(() => { if (left) waitingMessages.forget() }, [left])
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
      // Its App stops when the machine restarts, and what is known of the chat
      // here can be from before that: the machine is asked either way.
      ready: (row) => resumeChat(row.chat).catch((err) => {
        if (!/already running/i.test(err?.message ?? '')) throw err
      }),
      // The chat's own queue runs the message at once when nothing else does.
      deliver: (row) => queueMessage(row.chat, row.text, row.pointed, [], { requestId: row.request }),
      failed: (row, why) => { if (!isHosted(row.chat)) tellUnsent(row.chat, why) },
    })
  }, [waiting, cloud, devices, thisDevice, sessions, chats, queueMessage, resumeChat])
}
