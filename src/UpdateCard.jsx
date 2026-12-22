// The update's card in the corner: the question whether to look at all, then
// the offer itself. UpdateOffers raises it through the notification path.

import { useEffect, useRef, useSyncExternalStore } from 'react'
import { errorCopy } from './error-copy.js'
import { notify, settle } from './features/notify/notify.js'
import { signalRows } from './features/notify/signals.js'
import { openExternal } from './platform.js'
import { useConsole } from './state/console.jsx'
import { stopTargets } from './stop-everything.js'
import { cardModel, dialogOpen, installError, mayOffer } from './update-card.js'
import {
  answerUpdates,
  dismissOffer,
  installUpdate,
  markOfferShown,
  postponeUpdate,
  subscribeUpdates,
  updateState,
} from './updates.js'
import './panels.css'
import './update-card.css'

const RELEASE_PAGE = 'https://github.com/morewebs/RMA/releases/latest'
const KEY = 'update-offer'
// How often a held offer asks again whether the window is free.
const RETRY_MS = 30_000

function UpdateCard({ dismiss }) {
  const state = useSyncExternalStore(subscribeUpdates, updateState)
  const { sessions, thisDevice } = useConsole()
  const model = cardModel({
    offer: state.offer,
    available: state.available,
    installing: state.installing,
    error: installError(state) && state.available ? errorCopy(state.error) : null,
    runningChats: stopTargets(sessions ?? [], { thisDevice }).runningHere.length,
  })
  // Only a card that was really on screen counts as asked or announced.
  const offer = state.offer
  useEffect(() => { if (offer) markOfferShown(offer) }, [offer])

  const close = () => {
    dismissOffer()
    dismiss?.()
  }
  // The Settings switch can answer the question while the card is up, which
  // would leave an empty card with no button to close it.
  const empty = !model
  useEffect(() => { if (!model) close() }, [empty])
  if (!model) return null
  const run = (id) => {
    if (id === 'install') return installUpdate()
    if (id === 'page') return openExternal(state.available?.page ?? RELEASE_PAGE).catch(() => {})
    if (id === 'yes' || id === 'no') answerUpdates(id === 'yes')
    if (id === 'later') postponeUpdate()
    return close()
  }

  return (
    <div className="upd-card" role="group" aria-label={model.title}>
      <div className="pn-name">{model.title}</div>
      <div className="pn-detail upd-detail">{model.detail}</div>
      {model.chats && <div className="pn-detail upd-chats">{model.chats}</div>}
      <div className="upd-actions">
        {model.buttons.map((button) => (
          <button key={button.id} type="button" className="pn-btn" onClick={() => run(button.id)}>{button.label}</button>
        ))}
      </div>
    </div>
  )
}

/** Mounted once in the desktop main window. */
export default function UpdateOffers({ busy = false }) {
  const { sessions, chats, archived, devices, thisDevice } = useConsole()
  const state = useSyncExternalStore(subscribeUpdates, updateState)
  const pendingDecision = signalRows({ sessions, chats, archived, devices, thisDevice }).some((row) => row.attention)
  const raised = useRef(null)

  useEffect(() => {
    const { offer, offerId, available } = state
    if (!offer || raised.current === offerId) return
    const raise = () => {
      const held = busy || dialogOpen()
      if (!mayOffer({ offer, pendingDecision, busy: held })) return
      // One update card at a time: the newer offer replaces the older.
      if (raised.current !== null) settle(`${KEY}:${raised.current}`)
      raised.current = offerId
      notify('update', {
        key: `${KEY}:${offerId}`,
        sticky: true,
        sound: offer === 'announce',
        title: cardModel({ offer, available })?.title,
        render: UpdateCard,
      })
    }
    raise()
    if (raised.current === offerId) return
    const timer = setInterval(() => { if (raised.current !== offerId) raise() }, RETRY_MS)
    return () => clearInterval(timer)
  }, [state, busy, pendingDecision])

  return null
}
