import { useState } from 'react'
import { CaretDown, CaretRight, GitBranch, Pause, Stop, Trash } from '@phosphor-icons/react'
import { useConsole } from './state/console.jsx'
import { errorCopy } from './error-copy.js'
import { chatStatus } from './state/reducer.js'
import AgentAvatar from './AgentAvatar.jsx'
import { descendantsOf, isAlive, nameOf, stateWord, teamDot, teamSummary } from './team.js'
import { requestBeside } from './team-placement.js'
import './team.css'

/// The team under a chat: its workers, each one's state in the sidebar's
/// dot language, a way into each, and Stop. Shows only for a chat that has
/// workers. A worker is an ordinary chat - clicking its row opens it beside
/// this one, where the user can steer, stop or take it over.
export default function TeamBar({ chat, canAct }) {
  const { api, sessions, stopChat, stopTeam, interruptChat } = useConsole()
  const [open, setOpen] = useState(true)
  const [error, setError] = useState(null)
  const [cleaned, setCleaned] = useState(() => new Set())
  const members = descendantsOf(sessions, chat.id)
  if (members.length === 0) return null
  const running = members.filter(({ session }) => isAlive(session))
  const roll = teamDot(sessions, chat.id)
  const summary = teamSummary(sessions, chat.id)

  const act = async (run) => {
    setError(null)
    try {
      await run()
    } catch (err) {
      setError(errorCopy(err))
    }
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
                      onClick={() =>
                        act(async () => {
                          await api.cleanWorkerWorktree(chat.id, session.id)
                          setCleaned((prev) => new Set([...prev, session.id]))
                        })
                      }
                      title="Remove isolated worktree directory (keeps git branch)"
                    >
                      <Trash size={13} />
                      Clean
                    </button>
                  )}
                </div>
              </div>
            )
          })}
        </div>
      )}
      {error && <p className="cv-team-error">{error}</p>}
    </section>
  )
}
