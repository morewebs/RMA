// Collapsible right-hand `/btw` side-chat drawer beside the active chat.
//
// Shows a quoted message or diff excerpt anchor, runs lightweight read-only
// side Q&A without mutating the main transcript, and offers 1-click takeaway
// insertion back into the main composer via `onSendToMain(text)`.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import {
  ArrowBendUpLeft,
  ChatCircleText,
  FileCode,
  PaperPlaneTilt,
  TrashSimple,
  X,
} from '@phosphor-icons/react'
import { errorCopy } from './error-copy.js'
import { armRow, clearRow, rowIsArmed } from './row-confirm.js'
import {
  appendSideMessage,
  buildSideChatBrief,
  clearSideChat,
  formatTakeawayForMain,
  getSideChat,
  latestTakeawayCandidate,
  loadSideChats,
  normalizeSideAnchor,
  parseBtwCommand,
  saveSideChats,
  setSideAnchor,
} from './side-chat.js'
import './rewind-sidechat.css'

const ARM_CLEAR_KEY = 'clear-side-chat'

export default function SideChatDrawer({
  open = false,
  chat = null,
  anchor = null,
  initialQuestion = '',
  onAsk = null,
  onSendToMain = null,
  onClearAnchor = null,
  onClose,
}) {
  const [sessions, setSessions] = useState(loadSideChats)
  const sessionsRef = useRef(sessions)
  sessionsRef.current = sessions

  const [input, setInput] = useState(initialQuestion)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState(null)
  const [sentNote, setSentNote] = useState(null)
  const [armedClear, setArmedClear] = useState(null)
  const inputRef = useRef(null)
  const threadEndRef = useRef(null)

  const chatId = chat?.id ?? null

  const commitSessions = useCallback((next) => {
    sessionsRef.current = next
    setSessions(next)
    saveSideChats(next)
  }, [])

  // Sync incoming anchor prop into the active chat's side-chat session.
  useEffect(() => {
    if (!chatId || !anchor) return
    const normalized = normalizeSideAnchor(anchor)
    if (!normalized) return
    const next = setSideAnchor(sessionsRef.current, chatId, normalized)
    commitSessions(next)
  }, [chatId, anchor, commitSessions])

  // Pre-fill incoming `/btw <question>` text when opened with an initial prompt.
  useEffect(() => {
    if (!open) return
    if (initialQuestion) {
      const parsed = parseBtwCommand(initialQuestion)
      setInput(parsed ? parsed.question : initialQuestion)
    }
    setSentNote(null)
    setError(null)
    requestAnimationFrame(() => inputRef.current?.focus())
  }, [open, initialQuestion, chatId])

  useEffect(() => {
    if (!sentNote) return undefined
    const timer = setTimeout(() => setSentNote(null), 3500)
    return () => clearTimeout(timer)
  }, [sentNote])

  const session = useMemo(() => (chatId ? getSideChat(sessions, chatId) : null), [sessions, chatId])
  const activeAnchor = useMemo(
    () => normalizeSideAnchor(anchor) ?? session?.anchor ?? null,
    [anchor, session?.anchor],
  )
  const messages = session?.messages ?? []
  const takeawayCandidate = useMemo(() => latestTakeawayCandidate(session), [session])

  useEffect(() => {
    if (open && messages.length > 0) {
      threadEndRef.current?.scrollIntoView?.({ block: 'nearest' })
    }
  }, [open, messages.length])

  if (!open || !chatId) return null

  const clearArmed = rowIsArmed(armedClear, ARM_CLEAR_KEY)

  const handleSubmit = async (e) => {
    e?.preventDefault()
    if (busy) return
    const parsed = parseBtwCommand(input)
    const question = (parsed ? parsed.question : input).trim()
    if (!question) return

    setError(null)
    setSentNote(null)
    setInput('')

    const withUser = appendSideMessage(sessionsRef.current, chatId, {
      role: 'user',
      text: question,
    })
    commitSessions(withUser)

    if (!onAsk) return

    const brief = buildSideChatBrief({
      mainChat: chat,
      anchor: activeAnchor,
      question,
    })

    setBusy(true)
    try {
      const answer = await onAsk({ question, brief, anchor: activeAnchor, chat })
      const replyText =
        typeof answer === 'string'
          ? answer.trim()
          : typeof answer?.text === 'string'
            ? answer.text.trim()
            : ''
      if (replyText) {
        const withReply = appendSideMessage(sessionsRef.current, chatId, {
          role: 'assistant',
          text: replyText,
        })
        commitSessions(withReply)
      }
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setBusy(false)
    }
  }

  const sendConclusion = (conclusion, question = '') => {
    if (!onSendToMain) return
    const text = formatTakeawayForMain({
      conclusion,
      question,
      anchor: activeAnchor,
    })
    if (!text) return
    onSendToMain(text)
    setSentNote('Added takeaway to main composer.')
  }

  const removeAnchor = () => {
    commitSessions(setSideAnchor(sessionsRef.current, chatId, null))
    onClearAnchor?.()
  }

  return (
    <aside className="sc-drawer" aria-label="Side chat">
      <header className="sc-head">
        <div className="sc-head-title">
          <ChatCircleText size={15} weight="duotone" aria-hidden="true" />
          <h2>Side chat</h2>
          <span className="sc-badge">/btw</span>
        </div>
        <div className="sc-head-actions">
          {messages.length > 0 &&
            (clearArmed ? (
              <button
                type="button"
                className="rw-btn rw-btn--danger sc-clear-confirm"
                autoFocus
                onBlur={() => setArmedClear(clearRow())}
                onKeyDown={(e) => {
                  if (e.key === 'Escape') {
                    e.preventDefault()
                    setArmedClear(clearRow())
                  }
                }}
                onClick={() => {
                  setArmedClear(clearRow())
                  commitSessions(clearSideChat(sessionsRef.current, chatId))
                }}
              >
                Clear?
              </button>
            ) : (
              <button
                type="button"
                className="sc-icon-btn"
                title="Clear side chat"
                aria-label="Clear side chat"
                onClick={() => setArmedClear(armRow(armedClear, ARM_CLEAR_KEY))}
              >
                <TrashSimple size={14} />
              </button>
            ))}
          <button
            type="button"
            className="sc-icon-btn"
            title="Close side chat"
            aria-label="Close side chat"
            onClick={onClose}
          >
            <X size={14} weight="bold" />
          </button>
        </div>
      </header>

      <p className="sc-subhead">
        Read-only side thread anchored to <span className="pv">{chat.title ?? 'this chat'}</span>.
        Nothing here changes files or the main transcript.
      </p>

      {activeAnchor && (
        <section className="sc-anchor" aria-label="Quoted reference">
          <header className="sc-anchor-head">
            <span className="sc-anchor-loc pv">
              <FileCode size={12} aria-hidden="true" />
              {activeAnchor.file_path
                ? activeAnchor.line_range
                  ? `${activeAnchor.file_path}:${activeAnchor.line_range}`
                  : activeAnchor.file_path
                : activeAnchor.message_id
                  ? `Message ${activeAnchor.message_id}`
                  : 'Quoted excerpt'}
            </span>
            <button
              type="button"
              className="sc-icon-btn"
              title="Remove quote"
              aria-label="Remove quoted reference"
              onClick={removeAnchor}
            >
              <X size={11} weight="bold" />
            </button>
          </header>
          {activeAnchor.excerpt && <pre className="sc-anchor-excerpt pv">{activeAnchor.excerpt}</pre>}
        </section>
      )}

      {error && (
        <p className="rw-error sc-alert" role="alert">
          {error}
        </p>
      )}

      <div className="sc-thread" role="log" aria-live="polite" aria-label="Side chat messages">
        {messages.length === 0 ? (
          <p className="sc-empty">
            Ask a quick side question (or type <code>/btw &lt;question&gt;</code>) to explore an
            idea without derailing the active turn.
          </p>
        ) : (
          messages.map((msg, idx) => {
            const isAssistant = msg.role === 'assistant'
            const precedingUser = isAssistant
              ? messages.slice(0, idx).findLast((item) => item.role === 'user')?.text ?? ''
              : ''
            return (
              <article key={msg.id} className={`sc-msg sc-msg--${msg.role}`}>
                <div className="sc-msg-head">
                  <span>{isAssistant ? 'Answer' : 'You'}</span>
                  {isAssistant && onSendToMain && (
                    <button
                      type="button"
                      className="sc-inline-send"
                      onClick={() => sendConclusion(msg.text, precedingUser)}
                      title="Insert this answer into the main composer"
                    >
                      <ArrowBendUpLeft size={11} aria-hidden="true" />
                      Send to main
                    </button>
                  )}
                </div>
                <p className="sc-msg-body pv">{msg.text}</p>
              </article>
            )
          })
        )}
        {busy && <p className="sc-thinking">Checking read-only context...</p>}
        <div ref={threadEndRef} />
      </div>

      {sentNote && (
        <p className="sc-sent-note" role="status">
          {sentNote}
        </p>
      )}

      {takeawayCandidate && onSendToMain && (
        <div className="sc-takeaway-bar">
          <button
            type="button"
            className="rw-btn rw-btn--primary sc-takeaway-btn"
            onClick={() =>
              sendConclusion(takeawayCandidate.conclusion, takeawayCandidate.question)
            }
          >
            <ArrowBendUpLeft size={13} weight="bold" aria-hidden="true" />
            Send takeaway to main
          </button>
        </div>
      )}

      <form className="sc-composer" onSubmit={handleSubmit}>
        <textarea
          ref={inputRef}
          rows={2}
          value={input}
          onChange={(e) => setInput(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Escape') {
              e.preventDefault()
              if (input) setInput('')
              else onClose?.()
              return
            }
            if (e.key === 'Enter' && !e.shiftKey) {
              e.preventDefault()
              handleSubmit()
            }
          }}
          placeholder="Ask /btw a side question..."
          aria-label="Ask a side question"
          disabled={busy}
        />
        <div className="sc-composer-foot">
          <span className="sc-composer-hint">Enter to ask - Shift+Enter for newline</span>
          <button
            type="submit"
            className="rw-btn rw-btn--primary"
            disabled={busy || !input.trim()}
            aria-label="Send side question"
          >
            <PaperPlaneTilt size={12} weight="bold" aria-hidden="true" />
            Ask
          </button>
        </div>
      </form>
    </aside>
  )
}
