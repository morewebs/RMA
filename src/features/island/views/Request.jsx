// The card for the chat that needs an answer: the conversation's own approval
// and question cards, drawn in the island.

import { useEffect, useRef, useState } from 'react'
import { ArrowUpRight } from '@phosphor-icons/react'
import { chatQuestion } from '../../../chat-question.js'
import DecisionCard from '../../../DecisionCard.jsx'
import { toolTitle } from '../../../decision-text.js'
import { errorCopy } from '../../../error-copy.js'
import { t, tn } from '../../../i18n/index.js'
import QuestionCard from '../../../QuestionCard.jsx'
import { slotName } from '../model.js'
import Face from './Face.jsx'

// A card can arrive under a pointer about to click something else.
const GUARD_MS = 600

const isField = (el) => el?.tagName === 'TEXTAREA' || (el?.tagName === 'INPUT' && el.type === 'text')

export default function Request({ request, item, failed, slot, prefs, bots, sessions, onAnswer, onLater, onOpen, onType }) {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState(null)
  const shownAt = useRef(performance.now())
  useEffect(() => {
    shownAt.current = performance.now()
    setBusy(false)
    setError(null)
  }, [request.key])

  const question = item ? chatQuestion(item) : null
  const answer = async (decisionId, response) => {
    setBusy(true)
    setError(null)
    try {
      await onAnswer(decisionId, response)
    } catch (err) {
      setError(errorCopy(err))
      setBusy(false)
      throw err
    }
  }
  const guard = (event) => {
    if (event.detail > 0 && performance.now() - shownAt.current < GUARD_MS) {
      event.preventDefault()
      event.stopPropagation()
    }
  }

  return (
    <div className="isl-request">
      <div className="isl-card-head">
        {slot && <Face slot={slot} prefs={prefs} bots={bots} size={18} />}
        <span className="isl-name pv">{request.chat.title}</span>
        <span className="isl-sub">
          {[slot && slotName(slot.id, bots), item && !question && toolTitle(item.toolName)].filter(Boolean).join(' - ')}
        </span>
        {request.others > 0 && <span className="isl-queue">{tn('+{count} waiting', '+{count} waiting', request.others)}</span>}
        <button type="button" className="isl-text-button" onClick={onLater}>{t('Answer later')}</button>
        <button type="button" className="isl-text-button" onClick={(event) => onOpen(request.chat.id, event.shiftKey)}>
          {t('Open')}<ArrowUpRight aria-hidden="true" />
        </button>
      </div>
      <div className="isl-ask" onClickCapture={guard}
        onPointerDownCapture={(event) => { if (isField(event.target)) onType(event.target) }}>
        {!item ? (
          <p className="isl-note">{failed ? t('Open the chat to answer this one.') : t('Reading the request')}</p>
        ) : question ? (
          <QuestionCard key={item.id} item={item} model={question} onAnswer={answer} busy={busy} reachable />
        ) : (
          <>
            {!item.input && <p className="isl-note">{t('Open the chat to see what this changes.')}</p>}
            <DecisionCard item={item} chatId={request.chat.id} sessions={sessions} busy={busy} reachable
              onAnswer={(id, choice) => { answer(id, choice).catch(() => {}) }} />
          </>
        )}
        {error && !question && <p className="isl-error" role="alert">{error}</p>}
      </div>
    </div>
  )
}
