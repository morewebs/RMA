import { useRef, useSyncExternalStore } from 'react'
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

/// Why something did not go through, with another try where one can help.
export function ProblemNotice({ text, canRetry = false, onRetry = null }) {
  // The words stay while the line folds away.
  const last = useRef(text)
  if (text) last.current = text
  return (
    <Strip open={Boolean(text)} kind="problem" role="alert">
      <span className="cv-notice-text pv">{text || last.current}</span>
      {onRetry && (
        <span className="cv-notice-actions">
          <button type="button" className="cv-notice-act" disabled={!canRetry} onClick={onRetry}>Try again</button>
        </span>
      )}
    </Strip>
  )
}
