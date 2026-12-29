import { useEffect, useRef, useState, useSyncExternalStore } from 'react'
import { PencilSimple, X } from '@phosphor-icons/react'
import MotionFold from './MotionFold.jsx'
import { answerLine } from './composer-answer.js'
import { questionDrafts } from './question-drafts.js'
import './composer-notices.css'

/// A line along the top of the message box. The box grows upward to take it,
/// so the field and the buttons stay where they are.
function Strip({ open, kind, role, children }) {
  return (
    <div className="cv-strip" data-kind={kind}>
      <MotionFold open={open}>
        <div className="cv-notice" role={role}>{children}</div>
      </MotionFold>
    </div>
  )
}

/// While an App waits for an answer: what the message in the box will do, and
/// the other thing it can do.
export function QuestionNotice({ question, attached, canDismiss, onDismiss }) {
  const id = question?.item.id
  const draft = useSyncExternalStore(questionDrafts.subscribe, () => (id ? questionDrafts.read(id) : undefined))
  return (
    <Strip open={Boolean(question)} kind="question" role="status">
      <span className="cv-notice-text">{question && answerLine(question.model, draft, { attached })}</span>
      <span className="cv-notice-actions">
        <button type="button" className="cv-notice-act" disabled={!canDismiss} onClick={onDismiss}
          title="Close the question, stop this reply and send your message">
          Dismiss and send
        </button>
      </span>
    </Strip>
  )
}

/// What a new chat needs first, or should know: `children` are the words and
/// `actions` the buttons beside them. A `note` asks for nothing.
export function BoxNotice({ open, kind = 'attention', actions = null, children }) {
  return (
    <Strip open={open} kind={kind} role="status">
      <span className="cv-notice-text">{children}</span>
      {actions && <span className="cv-notice-actions">{actions}</span>}
    </Strip>
  )
}

const PASSING_MS = 4000

/// A line that slides up from behind the message box, stays a moment and goes
/// back. It shows each time `when` becomes a new value, and not while it is null.
export function PassingNote({ when, children }) {
  const [open, setOpen] = useState(false)
  useEffect(() => {
    if (!when) return
    setOpen(true)
    const timer = setTimeout(() => setOpen(false), PASSING_MS)
    return () => {
      clearTimeout(timer)
      setOpen(false)
    }
  }, [when])
  return (
    <div className="cv-passing">
      <MotionFold open={open}>
        <p role="status">{children}</p>
      </MotionFold>
    </div>
  )
}

/// Why something cannot go, or did not go through.
export function ProblemNotice({ text }) {
  // The words stay while the line folds away.
  const last = useRef(text)
  if (text) last.current = text
  return (
    <Strip open={Boolean(text)} kind="problem" role="alert">
      <span className="cv-notice-text pv">{text || last.current}</span>
    </Strip>
  )
}

/// Sending is said only when it takes long enough to wonder.
const SLOW_MS = 400
const FOLD_MS = 400

function HeldStrip({ message, open, sendingWords, canRetry, canEdit, onRetry, onEdit, onRemove }) {
  // The first frame is folded, so the line opens like every other one.
  const [ready, setReady] = useState(false)
  const failed = message.state === 'failed'
  useEffect(() => {
    if (failed) return setReady(true)
    const timer = setTimeout(() => setReady(true), SLOW_MS)
    return () => clearTimeout(timer)
  }, [failed])
  const words = message.text.trim() || (message.pictures > 1 ? `${message.pictures} attachments` : 'Attachment')
  return (
    <Strip open={open && ready} kind={failed ? 'problem' : 'note'} role={failed ? 'alert' : 'status'}>
      <span className="cv-notice-text cv-held">
        <span className="cv-held-words pv" dir="auto" title={words}>{words}</span>
        <span>{failed ? message.why : sendingWords}</span>
      </span>
      {failed && (
        <span className="cv-notice-actions">
          {message.again && <button type="button" className="cv-notice-act" disabled={!canRetry} onClick={() => onRetry(message)}>Try again</button>}
          <button type="button" className="cv-notice-act" aria-label="Edit this message" disabled={!canEdit} onClick={() => onEdit(message)}
            title={canEdit ? 'Edit this message' : 'Send or clear what is in the box to edit this message'}>
            <PencilSimple size={14} aria-hidden="true" />
          </button>
          <button type="button" className="cv-notice-act" aria-label="Remove this message" title="Remove" onClick={() => onRemove(message)}>
            <X size={14} aria-hidden="true" />
          </button>
        </span>
      )}
    </Strip>
  )
}

/// Messages that did not go through, each with its own words, apart from what
/// is being written now. `sendingWords` also shows the ones on their way, for
/// a box with no conversation over it to show them in.
export function HeldMessages({ messages, sendingWords = null, ...actions }) {
  const wanted = messages.filter((message) => message.state === 'failed' || (sendingWords && message.state === 'sending'))
  // One that is settled stays until its line has folded.
  const [kept, setKept] = useState(wanted)
  const rows = [...kept.filter((old) => !wanted.some(({ id }) => id === old.id)), ...wanted]
  const ids = wanted.map(({ id }) => id).join()
  useEffect(() => {
    setKept((old) => [...old.filter((each) => !wanted.some(({ id }) => id === each.id)), ...wanted])
    const timer = setTimeout(() => setKept(wanted), FOLD_MS)
    return () => clearTimeout(timer)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [ids])
  return rows.map((message) => (
    <HeldStrip key={message.id} message={message} open={wanted.includes(message)} sendingWords={sendingWords} {...actions} />
  ))
}
