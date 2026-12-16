import { useEffect, useRef, useState } from 'react'
import { CaretDown, CaretRight, GitBranch, Pause, Stop, Trash } from '@phosphor-icons/react'
import { useConsole } from './state/console.jsx'
import { errorCopy } from './error-copy.js'
import { chatStatus } from './state/reducer.js'
import AgentAvatar from './AgentAvatar.jsx'
import MotionFold from './MotionFold.jsx'
import { descendantsOf, discardCopy, isAlive, nameOf, stateWord, teamDot, teamSummary } from './team.js'
import { requestBeside } from './team-placement.js'
import './team.css'

// The daemon's name for a clean it held back over uncommitted work.
const UNCOMMITTED = 'uncommitted_changes'

// The question a held-back clean asks. The worker's name stands on its own
// so privacy mode blurs it like every other chat title.
function DiscardQuestion({ discard }) {
  const text = discardCopy(discard)
  const name = nameOf(discard.session)
  if (!text.startsWith(name)) return <p className="pv">{text}</p>
  return (
    <p>
      <span className="pv">{name}</span>
      {text.slice(name.length)}
    </p>
  )
}

/// The team under a chat: its workers, each one's state in the sidebar's
/// dot language, a way into each, and Stop. Shows only for a chat that has
/// workers. A worker is an ordinary chat - clicking its row opens it beside
/// this one, where the user can steer, stop or take it over.
export default function TeamBar({ chat, canAct }) {
  const { api, sessions, stopChat, stopTeam, interruptChat } = useConsole()
  const [open, setOpen] = useState(true)
  const [error, setError] = useState(null)
  const [cleaned, setCleaned] = useState(() => new Set())
  // A clean the daemon held back because it would delete work the worker
  // never committed: the person decides, in the slot under the rows.
  const [discard, setDiscard] = useState(null)
  // The question takes the focus when it opens, on the answer that deletes
  // nothing, and hands it back to the button that asked.
  const keepButton = useRef(null)
  const asker = useRef(null)
  useEffect(() => {
    if (discard) keepButton.current?.focus({ preventScroll: true })
  }, [discard])
  const members = descendantsOf(sessions, chat.id)
  if (members.length === 0) return null
  const running = members.filter(({ session }) => isAlive(session))
  const roll = teamDot(sessions, chat.id)
  const summary = teamSummary(sessions, chat.id)

  const act = async (run) => {
    setError(null)
    setDiscard(null)
    try {
      await run()
    } catch (err) {
      setError(errorCopy(err))
    }
  }

  const clean = async (session, force) => {
    setError(null)
    try {
      await api.cleanWorkerWorktree(chat.id, session.id, { force })
      setCleaned((prev) => new Set([...prev, session.id]))
      setDiscard(null)
    } catch (err) {
      if (!force && err?.code === UNCOMMITTED) {
        setDiscard({ session, changes: Number(err.body?.uncommitted) || 0 })
        return
      }
      setDiscard(null)
      setError(errorCopy(err))
    }
  }

  const keep = () => {
    setDiscard(null)
    if (asker.current?.isConnected) asker.current.focus({ preventScroll: true })
  }

  return (
    <section className="cv-team" aria-label="Workers">
      <div className="cv-team-bar">
        <button
          type="button"
          className="cv-team-head"
          onClick={() => setOpen(!open)}
          aria-expanded={open}
        >
          {open ? <CaretDown size={11} /> : <CaretRight size={11} />}
          <span className="cv-team-title">Workers ({members.length})</span>
          {roll && <span className={`dot dot--${roll}`} />}
          {summary && <span className="cv-team-summary">{summary}</span>}
        </button>
        {canAct && running.length > 0 && (
          <button
            type="button"
            className="cv-team-btn"
            onClick={() => act(() => stopTeam(chat.id))}
            title="Stop every worker that is still running - this chat stays up"
          >
            <Stop size={14} weight="fill" />
            Stop all
          </button>
        )}
      </div>
      {open && (
        <div className="cv-team-rows">
          {members.map(({ session, depth }) => {
            const branch = session.parent?.worktree_branch
            const isWorktree = session.parent?.workspace_mode === 'worktree'
            const isBusy = ['starting', 'working', 'waiting'].includes(session.status)
            const canClean =
              canAct &&
              isWorktree &&
              !isBusy &&
              !cleaned.has(session.id) &&
              typeof api?.cleanWorkerWorktree === 'function'
            return (
              <div
                key={session.id}
                className="cv-team-row"
                style={depth > 1 ? { paddingLeft: 6 + (depth - 1) * 16 } : undefined}
              >
                <AgentAvatar agent={session} size={22} showAppBadge />
                <button
                  type="button"
                  className="cv-team-name pv"
                  onClick={() => requestBeside({ from: chat.id, chat: session.id })}
                  title="Open beside this chat"
                >
                  {nameOf(session)}
                </button>
                {/* The branch, the state and the actions. They sit on the row in
                    a wide pane and take the line under the name in a narrow one. */}
                <div className="cv-team-meta">
                  {branch && (
                    <span className="cv-team-branch" title={`Isolated worktree branch ${branch}`}>
                      <GitBranch size={11} />
                      <span>{branch}</span>
                    </span>
                  )}
                  <span className="cv-team-state">
                    <span className={`dot dot--${chatStatus(session.status)}`} />
                    {stateWord(session.status)}
                  </span>
                  <div className="cv-team-actions">
                    {canAct && session.status === 'working' && (
                      <button
                        type="button"
                        className="cv-team-btn"
                        onClick={() => act(() => interruptChat(session.id))}
                        title="Interrupt current turn (keeps worker alive)"
                      >
                        <Pause size={13} weight="fill" />
                        Interrupt
                      </button>
                    )}
                    {canAct && isAlive(session) && (
                      <button
                        type="button"
                        className="cv-team-btn"
                        onClick={() => act(() => stopChat(session.id))}
                        title="Stop this worker"
                      >
                        <Stop size={14} weight="fill" />
                        Stop
                      </button>
                    )}
                    {canClean && (
                      <button
                        type="button"
                        className="cv-team-btn"
                        onClick={(event) => {
                          asker.current = event.currentTarget
                          clean(session, false)
                        }}
                        title={
                          isAlive(session)
                            ? 'Stop this worker and remove its worktree folder (keeps the git branch)'
                            : 'Remove the worktree folder (keeps the git branch)'
                        }
                      >
                        <Trash size={13} />
                        Clean
                      </button>
                    )}
                  </div>
                </div>
              </div>
            )
          })}
        </div>
      )}
      {/* The question unfolds under the rows, so the thread below is eased
          down instead of jumping. */}
      <MotionFold open={Boolean(discard)}>
        {discard && (
          <div
            className="cv-team-confirm"
            role="alertdialog"
            aria-label="Discard uncommitted work"
            onKeyDown={(event) => {
              if (event.key === 'Escape') keep()
            }}
          >
            <DiscardQuestion discard={discard} />
            <div className="cv-team-confirm-actions">
              <button ref={keepButton} type="button" className="cv-team-btn" onClick={keep}>
                Keep the worktree
              </button>
              <button
                type="button"
                className="cv-team-btn cv-team-btn--danger"
                onClick={() => clean(discard.session, true)}
              >
                <Trash size={13} />
                Discard and clean
              </button>
            </div>
          </div>
        )}
      </MotionFold>
      {error && <p className="cv-team-error">{error}</p>}
    </section>
  )
}
