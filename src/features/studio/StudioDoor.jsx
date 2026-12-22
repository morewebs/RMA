import { useEffect, useRef, useState } from 'react'
import { errorCopy } from '../../error-copy.js'
import { harnessLabel } from '../../harness-names.js'
import { t } from '../../i18n/index.js'
import { useConsole } from '../../state/console.jsx'
import { choiceOrder, createGuard, loadedFor, pendingDecision, requestText } from './door.js'

// The oldest waiting request, answered through the same route as in its chat.
export default function StudioDoor({ row, count, onOpenChat }) {
  const { api, answerDecision } = useConsole()
  const [loaded, setLoaded] = useState({ chat: null, request: null, decision: null, error: null })
  const [sent, setSent] = useState(null)
  const [guard] = useState(() => createGuard())
  const [, setArmed] = useState(0)
  const timer = useRef(null)
  const chat = row?.id ?? null
  const request = row?.attention?.id ?? null

  useEffect(() => {
    if (!chat || !api) return undefined
    let current = true
    setSent(null)
    api.decisions(chat).then(
      (list) => { if (current) setLoaded({ chat, request, decision: pendingDecision(list, request), error: null }) },
      (error) => { if (current) setLoaded({ chat, request, decision: null, error }) },
    )
    return () => { current = false }
  }, [api, chat, request])

  const fresh = loadedFor(loaded, chat, request)
  const decision = fresh?.decision ?? null
  const id = decision?.id ?? null

  useEffect(() => {
    if (!id) return undefined
    guard.show(id)
    timer.current = setTimeout(() => setArmed((n) => n + 1), 600)
    return () => clearTimeout(timer.current)
  }, [guard, id])

  if (!row) return null
  const app = harnessLabel(row.harness)
  const question = (decision?.kind ?? row.attention?.kind) === 'question'

  const answer = async (choice) => {
    if (!guard.open(id)) return
    setSent({ id })
    try {
      await answerDecision(id, choice)
    } catch (error) {
      setSent({ id: null, error })
    }
  }

  const problem = sent?.error ?? fresh?.error

  return (
    <div className="stu-card" key={chat}>
      <div className="stu-card-head">
        <span className="stu-card-title">
          {question ? t('{app} has a question', { app }) : t('{app} needs permission', { app })}
        </span>
        {count > 1 && <span className="stu-card-count">1/{count}</span>}
      </div>
      {!question && <code className="stu-card-text pv">{requestText(decision)}</code>}
      {problem && <div className="stu-card-error" role="status">{errorCopy(problem)}</div>}
      <div className="stu-card-actions">
        <button type="button" className="pn-btn" onClick={() => onOpenChat(chat)}>{t('Open chat')}</button>
        {!question && choiceOrder(decision?.options).map((option, index, all) => (
          <button
            key={option.id}
            type="button"
            className={index === all.length - 1 ? 'pn-btn stu-primary' : 'pn-btn'}
            disabled={sent?.id === id}
            onClick={() => answer(option.id)}
          >
            {option.label}
          </button>
        ))}
      </div>
    </div>
  )
}
