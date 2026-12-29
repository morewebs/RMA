// The card for the chat that needs an answer: the conversation's own approval
// and question cards, drawn in the island.

import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { ArrowUpRight } from '@phosphor-icons/react'
import { isBrowserTool } from '../../../browser-tools.js'
import { chatQuestion } from '../../../chat-question.js'
import { isCommandRun } from '../../../command-card.js'
import DecisionCard from '../../../DecisionCard.jsx'
import { machineAsk, toolTitle } from '../../../decision-text.js'
import { errorCopy } from '../../../error-copy.js'
import { t, tn } from '../../../i18n/index.js'
import QuestionCard from '../../../QuestionCard.jsx'
import { isTeamTool } from '../../../team.js'
import { slotName } from '../model.js'
import { answerable, armed, askedText, readFirst } from '../safety.js'
import Face from './Face.jsx'

const isField = (el) => el?.tagName === 'TEXTAREA' || (el?.tagName === 'INPUT' && el.type === 'text')

// Commands and the team's and browser's tools are drawn by the card's own
// parts; anything else is written out as lines rather than raw JSON.
const readable = (item) => (isCommandRun(item.input) || isTeamTool(item.toolName) || isBrowserTool(item.toolName) || machineAsk(item)
  ? item : { ...item, input: askedText(item.input) })

const titleOf = (name) => (name === 'ExitPlanMode' ? t('Plan') : toolTitle(name))

export default function Request({ request, item, failed, slot, prefs, bots, sessions, tools, onAnswer, onLater, onOpen, onType }) {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState(null)
  const shownAt = useRef(null)
  useEffect(() => {
    setBusy(false)
    setError(null)
  }, [request.key])
  // A card can arrive under a pointer about to click something else, and its
  // buttons arrive after it: the time is taken when they do.
  useLayoutEffect(() => { shownAt.current = performance.now() }, [request.key, item?.id])

  const question = item ? chatQuestion(item) : null
  const machine = machineAsk(item)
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
  const refuse = (event) => {
    event.preventDefault()
    event.stopPropagation()
  }
  // Keys press buttons too: the same wait, and a held key never answers.
  const guard = (event) => { if (!armed(shownAt.current, performance.now())) refuse(event) }
  const noRepeat = (event) => { if (event.repeat && (event.key === 'Enter' || event.key === ' ')) refuse(event) }

  return (
    <div className="isl-request">
      <div className="isl-card-head">
        {slot && <Face slot={slot} prefs={prefs} bots={bots} size={18} />}
        <span className="isl-name pv">{request.chat.title}</span>
        <span className="isl-sub">
          {slot && <span className={slot.id.startsWith('bot:') ? 'pv' : undefined}>{slotName(slot.id, bots)}</span>}
          {item && !question && !machine && `${slot ? ' - ' : ''}${titleOf(item.toolName)}`}
        </span>
        {request.others > 0 && <span className="isl-queue">{tn('+{count} waiting', '+{count} waiting', request.others)}</span>}
        <button type="button" className="isl-text-button" onClick={onLater}>{t('Answer later')}</button>
        <button type="button" className="isl-text-button" onClick={(event) => onOpen(request.chat.id, event.shiftKey)}>
          {t('Open')}<ArrowUpRight aria-hidden="true" />
        </button>
        {tools}
      </div>
      {/* A new element for each request, so focus never carries an answer over. */}
      <div className="isl-ask" key={request.key} onClickCapture={guard} onKeyDownCapture={noRepeat}
        onPointerDownCapture={(event) => { if (isField(event.target)) onType(event.target) }}>
        {!item ? (
          <p className="isl-note">{failed ? t('Open the chat to answer this one.') : t('Reading the request')}</p>
        ) : question ? (
          <QuestionCard key={item.id} item={item} model={question} onAnswer={answer} busy={busy} reachable />
        ) : answerable(item) ? (
          <>
            {machine && <p className="isl-asks pv">{machine.title}</p>}
            <DecisionCard item={readable(item)} chatId={request.chat.id} sessions={sessions} busy={busy} reachable
              onAnswer={(id, choice) => { answer(id, choice).catch(() => {}) }} />
          </>
        ) : (
          <p className="isl-note">{readFirst(item.toolName)}</p>
        )}
        {error && !question && <p className="isl-error" role="alert">{error}</p>}
      </div>
    </div>
  )
}
