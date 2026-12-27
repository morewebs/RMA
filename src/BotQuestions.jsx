// What a bot asks its person outside a turn, as cards in the conversation:
// the same place its approvals are, just above the composer.

import { useState } from 'react'
import { PaperPlaneTilt, X } from '@phosphor-icons/react'
import { GUARD_ACTIONS, connectorLabel, openBotQuestions, partitionBotThreads } from './bots.js'
import { relativeTime } from './relative-time.js'

const DEFAULT_QUICK_REPLIES = ['Approve', 'Ask for details', 'Hold']

function Card({ title, copy = null, meta, replies, placeholder, onReply, onDismiss, dismissLabel }) {
  const [draft, setDraft] = useState('')
  const reply = (text) => {
    const clean = String(text ?? '').trim()
    if (clean) onReply(clean)
  }
  return (
    <article className="bp-card">
      <div className="bp-card-head">
        <strong className="pv">{title}</strong>
        <button type="button" className="bp-icon" title={dismissLabel} aria-label={`${dismissLabel}: ${title}`} onClick={onDismiss}>
          <X size={12} aria-hidden="true" />
        </button>
      </div>
      {copy && <p className="pv">{copy}</p>}
      {meta.length > 0 && <p className="bp-card-meta">{meta.join(' · ')}</p>}
      <div className="bp-card-replies" role="group" aria-label="Suggested replies">
        {replies.map((label) => (
          <button key={label} type="button" className="bt-reply-chip" onClick={() => reply(label)}>{label}</button>
        ))}
      </div>
      <form onSubmit={(event) => { event.preventDefault(); reply(draft) }}>
        <input type="text" value={draft} placeholder={placeholder} aria-label={`Answer ${title}`} onChange={(event) => setDraft(event.target.value)} />
        <button type="submit" className="bp-icon" disabled={!draft.trim()} title="Send answer" aria-label="Send answer">
          <PaperPlaneTilt size={14} weight="bold" aria-hidden="true" />
        </button>
      </form>
    </article>
  )
}

/// Asked once of a bot whose folder limit was on before it did anything. Until
/// then the limit applies.
export function FolderLimitNotice({ title, copy, onKeep, onTurnOff }) {
  return (
    <div className="bp-cards" role="region" aria-label="Folder limit">
      <article className="bp-card">
        <div className="bp-card-head"><strong className="pv">{title}</strong></div>
        <p className="pv">{copy}</p>
        <div className="bp-card-replies">
          <button type="button" className="bt-reply-chip" onClick={onKeep}>Keep the limit</button>
          <button type="button" className="bt-reply-chip" onClick={onTurnOff}>Turn it off</button>
        </div>
      </article>
    </div>
  )
}

export default function BotQuestions({ bot, onRespondQuestion, onDismissQuestion, onReplyThread, onCloseThread }) {
  const questions = openBotQuestions(bot)
  const { needsYou } = partitionBotThreads(bot?.threads)
  if (!questions.length && !needsYou.length) return null
  const id = bot.config.id
  const orDefault = (replies) => (Array.isArray(replies) && replies.length ? replies : DEFAULT_QUICK_REPLIES)
  return (
    <div className="bp-cards" role="region" aria-label="Needs you">
      {questions.map((question) => (
        <Card key={question.id} title={question.question} replies={orDefault(question.suggested_replies)}
          meta={question.created_at > 0 ? [relativeTime(question.created_at)] : []} placeholder="Answer this question"
          onReply={(text) => onRespondQuestion(id, question.id, text)}
          dismissLabel="Dismiss question" onDismiss={() => onDismissQuestion(id, question.id)} />
      ))}
      {needsYou.map((thread) => (
        <Card key={thread.id} title={thread.title} copy={thread.summary} replies={orDefault(thread.quick_replies)}
          meta={[
            GUARD_ACTIONS[thread.guard_action]?.label, thread.connector && connectorLabel(thread.connector),
            thread.requester && `by ${thread.requester}`, thread.updated_at > 0 && relativeTime(thread.updated_at),
          ].filter(Boolean)} placeholder="Write a reply"
          onReply={(text) => onReplyThread(id, thread.id, text)}
          dismissLabel="Mark closed" onDismiss={() => onCloseThread(id, thread.id)} />
      ))}
    </div>
  )
}
