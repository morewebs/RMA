import { useEffect, useState } from 'react'
import { deviceName } from './cloud.js'
import { errorCopy } from './error-copy.js'
import { chatMoves, moveWindow, moveWords } from './machine-moves.js'
import { openMoved } from './open-moved.js'
import { useConsole } from './state/console.jsx'
import { toastStore } from './toasts.js'
import './move-away.css'

/** In place of the message box, while a chat moves and once it goes on elsewhere. */
export default function MovedLine({ chat, move: followed, reachable }) {
  const { apiFor, devices, thisDevice, sessions, takeSession } = useConsole()
  const [busy, setBusy] = useState(false)
  const [problem, setProblem] = useState(null)
  const to = chat.movedTo
  const of = (device) => apiFor(device && device !== thisDevice ? device : null)
  const nameOf = (device) => (device === thisDevice ? 'this computer' : deviceName(devices, device))

  const run = async (work) => {
    setBusy(true)
    setProblem(null)
    toastStore.dismissKey(`move-${chat.id}`)
    try {
      await work()
    } catch (err) {
      setProblem(errorCopy(err))
    } finally {
      setBusy(false)
    }
  }
  const open = () => run(async () => {
    const known = (sessions ?? []).find((session) => session.id === to.chat) ?? null
    if (!await openMoved(to, { api: of(to.device), known, from: chat.id })) setProblem(`The chat on ${nameOf(to.device)} could not be opened. It may be offline, or the chat was deleted there.`)
  })
  // Begun in another window or on another device, it is followed here too.
  const going = to ? null : chat.movingTo?.device ?? null
  const following = Boolean(followed)
  useEffect(() => {
    if (!going || following || !reachable) return
    chatMoves.adopt({ chat: chat.id, title: chat.title, harness: chat.harness, from: chat.executor ?? null, to: going, name: nameOf(going) })
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chat.id, going, following, reachable])
  const move = followed ?? { step: 'packing', name: nameOf(going), title: chat.title }
  const goOn = () => run(async () => {
    const session = await chatMoves.stay(chat.id, chat.executor)
    takeSession(chat.id, { ...session, executor: session.executor ?? chat.executor ?? null })
  })

  if (!to) {
    return (
      <div className="ma-line">
        <p role="status">{!move.unsure && <>Moving to <span className="pv">{move.name}</span>. </>}{moveWords(move, { to: move.name, from: nameOf(chat.executor ?? thisDevice) })}.</p>
        <span>{move.unsure && reachable && <button type="button" className="pn-btn" disabled={busy} onClick={goOn}>Continue here instead</button>}<button type="button" className="pn-btn" onClick={() => moveWindow.ask({ id: chat.id, title: move.title, executor: chat.executor, harness: chat.harness })}>Show</button></span>
        {problem && <p className="ma-problem" role="alert">{problem}</p>}
      </div>
    )
  }
  return (
    <div className="ma-line">
      <p role="status">This chat continues on <span className="pv">{nameOf(to.device)}</span>.</p>
      <span>
        {reachable && <button type="button" className="pn-btn" disabled={busy} onClick={goOn}>Continue here instead</button>}
        <button type="button" className="pn-btn" disabled={busy} onClick={open}>Open</button>
      </span>
      {problem && <p className="ma-problem" role="alert">{problem}</p>}
    </div>
  )
}
