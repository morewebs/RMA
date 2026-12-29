// Follows the moves of chats to other machines, in each window of RMA. It
// holds the window that asks for one, and says how one ended when that window
// is closed.

import { useEffect, useRef, useSyncExternalStore } from 'react'
import MoveAwayModal from './MoveAwayModal.jsx'
import { chatMoves, moveWindow } from './machine-moves.js'
import { openMoved } from './open-moved.js'
import { useConsole } from './state/console.jsx'
import { toastStore } from './toasts.js'

/** The machine asks another one before it answers. */
export const PATIENCE = { timeoutMs: 65_000 }

export default function MoveWatcher() {
  const { apiFor, thisDevice, takeSession, connection } = useConsole()
  const chat = useSyncExternalStore(moveWindow.subscribe, moveWindow.read)
  const at = useRef(null)
  at.current = {
    of: (device) => apiFor(device && device !== thisDevice ? device : null),
    takeSession,
    here: thisDevice,
  }
  const connected = connection.state === 'connected'
  useEffect(() => {
    if (!connected) return undefined
    return chatMoves.connect({
      call: (device, method, path, body = null) => at.current.of(device).call(method, path, body, PATIENCE),
      // This computer lets in the one chat its person asked for.
      letIn(move, what) {
        const { of, here } = at.current
        return move.to === here ? of(null).call('POST', '/moves/expect', { from: move.from, chat: move.chat, for: what }) : null
      },
      ended(move, seen) {
        const { of } = at.current
        // The chat here is one to read from now on, and leaves the lists.
        of(move.from).session(move.chat)
          .then((session) => at.current.takeSession(move.chat, { ...session, executor: session.executor ?? move.from }))
          .catch(() => { /* The next look at the list says it. */ })
        if (seen) return
        const card = { key: `move-${move.chat}` }
        if (move.step === 'failed') {
          const again = { id: move.chat, title: move.title, executor: move.from, harness: move.harness }
          toastStore.push({
            ...card, tone: 'attention', sticky: true, title: `${move.title} did not move`, body: 'It stays where it was.',
            actions: [{ label: 'Show why', run: () => moveWindow.ask(again) }],
          })
        } else {
          const to = { device: move.to, chat: move.there }
          toastStore.push({
            ...card, title: `${move.title} is on ${move.name} now`,
            actions: [{ label: 'Open', run: () => void openMoved(to, { api: of(move.to), from: move.chat }) }],
          })
        }
      },
    })
  }, [connected])
  return chat && <MoveAwayModal key={chat.id} chat={chat} onClose={() => moveWindow.ask(null)} />
}
