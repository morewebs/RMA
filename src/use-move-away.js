import { useSyncExternalStore } from 'react'
import { chatAccess } from './cloud.js'
import { chatMoves, machinesFor, mayLeave, moveWindow } from './machine-moves.js'
import { useConsole } from './state/console.jsx'

/** "Move to another machine" for the menu of any chat, or nothing where it cannot go. */
export function useMoveAway() {
  const { devices, thisDevice, cloud } = useConsole()
  return (chat) => {
    const access = chatAccess(chat, devices, thisDevice, cloud)
    const machines = machinesFor(devices, { from: chat.executor, thisDevice })
    return mayLeave(chat, { access, cloud, machines }) && {
      onSelect: () => moveWindow.ask({ id: chat.id, title: chat.title, executor: chat.executor ?? null, harness: chat.harness }),
    }
  }
}

/** The move of one chat, or null. */
export const useChatMove = (chat) => useSyncExternalStore(chatMoves.subscribe, () => chatMoves.read().get(chat) ?? null)
