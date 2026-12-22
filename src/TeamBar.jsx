import { Fragment, useEffect, useRef, useState } from 'react'
import { CaretDown, CaretRight, GitBranch, Pause, Stop, Trash } from '@phosphor-icons/react'
import { useConsole } from './state/console.jsx'
import { errorCopy } from './error-copy.js'
import { chatStatus } from './state/reducer.js'
import AgentAvatar from './AgentAvatar.jsx'
import MotionFold from './MotionFold.jsx'
import { descendantsOf, discardCopy, isAlive, nameOf, stateWord, teamDot, teamSummary } from './team.js'
import { requestBeside } from './team-placement.js'
import { FAILED, isLive, runsElsewhere } from './stop-tree.js'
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

// "One more worker did not stop", for a worker the list has not shown yet.
function strayLine(strays) {
  const reason = strays[0]?.reason ? ` ${strays[0].reason}` : ''
  return strays.length === 1
    ? `One more worker did not stop.${reason}`
    : `${strays.length} more workers did not stop.${reason}`
}

/// The team under a chat: its workers, each one's state in the sidebar's
/// dot language, a way into each, and Stop. Shows only for a chat that has
/// workers. A worker is an ordinary chat - clicking its row opens it beside
/// this one, where the user can steer, stop or take it over.
export default function TeamBar({ chat, canAct }) {
  const { api, chatApi, sessions, stopChat, stopTeam, interruptChat, thisDevice } = useConsole()
  const [open, setOpen] = useState(true)
  // A failure no row owns: one the bar's own Stop all met as a whole.
  const [error, setError] = useState(null)
  // Each row's own outcome: an action on it that failed, or a stop that did
  // not stop it. It shows in the slot under that row while it still holds: a
  // stop's, while the worker is still running; any other, while the row
  // stays in the state it was in when the answer came (read then, not when
  // the button was pressed, since a stop can take many seconds).
  const [notes, setNotes] = useState({})
  const [cleaned, setCleaned] = useState(() => new Set())
  // A clean the daemon held back because it would delete work the worker
  // never committed: the person decides, in the slot under the rows.
  const [discard, setDiscard] = useState(null)
  // The question takes the focus when it opens, on the answer that deletes
  // nothing, and hands it back to the button that asked.
  const keepButton = useRef(null)
  const asker = useRef(null)
  // The list as of the latest render, for answers that land renders later.
  const latest = useRef(sessions)
  latest.current = sessions
  useEffect(() => {
    if (discard) keepButton.current?.focus({ preventScroll: true })
  }, [discard])
  // A stop's note goes for good once its worker is down, so a worker that
  // is resumed later does not show the old reason again.
  useEffect(() => {
    setNotes((prev) => {
      let next = null
      for (const [id, note] of Object.entries(prev)) {
        if (!note.whileLive || isLive((sessions ?? []).find((s) => s.id === id))) continue
        next = next ?? { ...prev }
        delete next[id]
      }
      return next ?? prev
    })
  }, [sessions, notes])
  const members = descendantsOf(sessions, chat.id)
  if (members.length === 0) return null
  // Team actions run on the daemon that runs this chat. A lead on another
  // machine is cleaned there: this computer's copy has no worktree to clean.
  const teamApi = typeof chatApi === 'function' ? chatApi(chat.id) : api
  // That daemon does not take a clean from another device, so Clean is
  // offered only for a lead this computer runs.
  const executor = sessions.find((s) => s.id === chat.id)?.executor ?? chat.executor ?? null
  const runsHere = !runsElsewhere(executor, thisDevice ?? null)
  const running = members.filter(({ session }) => isAlive(session))
  const roll = teamDot(sessions, chat.id)
  const summary = teamSummary(sessions, chat.id)

  const statusNow = (id) => latest.current?.find((s) => s.id === id)?.status
  const setNote = (session, text, { whileLive = false } = {}) =>
    setNotes((prev) => {
      const next = { ...prev }
      if (text) next[session.id] = { text, status: statusNow(session.id) ?? session.status, whileLive }
      else delete next[session.id]
      return next
    })
  const noteOf = (session) => {
    const note = notes[session.id]
    if (note?.whileLive) return isLive(session) ? note.text : null
    return note && note.status === session.status ? note.text : null
  }

  // One row's action: its failure is that row's to show.
  const act = async (session, run, { whileLive = false } = {}) => {
    setError(null)
    setDiscard(null)
    setNote(session, null)
    try {
      await run()
    } catch (err) {
      setNote(session, errorCopy(err), { whileLive })
    }
  }

  // Everyone under this chat, in one stop on the daemon that runs it. Each
  // worker that did not stop is named on its own row with why, for as long
  // as it is still running; one the list does not show yet is counted on the
  // bar's line. The rows are the ones on screen when the answer lands.
  const stopAll = async () => {
    setError(null)
    setDiscard(null)
    try {
      const outcome = await stopTeam(chat.id)
      const shown = descendantsOf(latest.current, chat.id)
      const next = {}
      const strays = []
      for (const member of outcome?.members ?? []) {
        if (member.outcome !== FAILED) continue
        const row = shown.find(({ session }) => session.id === member.id)?.session
        if (row) next[member.id] = { text: member.reason, status: row.status, whileLive: true }
        else if (member.id !== chat.id) strays.push(member)
      }
      setNotes(next)
      if (strays.length) setError(strayLine(strays))
    } catch (err) {
      setError(errorCopy(err))
    }
  }

  const clean = async (session, force) => {
    setError(null)
    setNote(session, null)
    try {
      await teamApi.cleanWorkerWorktree(chat.id, session.id, { force })
      setCleaned((prev) => new Set([...prev, session.id]))
      setDiscard(null)
    } catch (err) {
      if (!force && err?.code === UNCOMMITTED) {
        setDiscard({ session, changes: Number(err.body?.uncommitted) || 0 })
        return
      }
      setDiscard(null)
      setNote(session, errorCopy(err))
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
          {open ? <CaretDown size={11} /> : <CaretRight className="rtl-flip" size={11} />}
          <span className="cv-team-title">Workers ({members.length})</span>
          {roll && <span className={`dot dot--${roll}`} />}
          {summary && <span className="cv-team-summary">{summary}</span>}
        </button>
        {canAct && running.length > 0 && (
          <button
            type="button"
            className="cv-team-btn"
            onClick={stopAll}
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
              runsHere &&
              isWorktree &&
              !isBusy &&
              !cleaned.has(session.id) &&
              typeof teamApi?.cleanWorkerWorktree === 'function'
            const note = noteOf(session)
            return (
              <Fragment key={session.id}>
              <div
                className="cv-team-row"
                style={depth > 1 ? { paddingInlineStart: 6 + (depth - 1) * 16 } : undefined}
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
                  {session.status === 'waiting' ? (
                    // Waiting for the user: the state is the way to what it
                    // waits on, opened beside this chat at that decision.
                    <button
                      type="button"
                      className="cv-team-state cv-team-state--ask"
                      onClick={() => requestBeside({ from: chat.id, chat: session.id, decision: session.attention?.id ?? null })}
                      title="Open this worker at what it is waiting for"
                    >
                      <span className={`dot dot--${chatStatus(session.status)}`} />
                      {stateWord(session.status)}
                    </button>
                  ) : (
                    <span className="cv-team-state">
                      <span className={`dot dot--${chatStatus(session.status)}`} />
                      {stateWord(session.status)}
                    </span>
                  )}
                  <div className="cv-team-actions">
                    {canAct && session.status === 'working' && (
                      <button
                        type="button"
                        className="cv-team-btn"
                        onClick={() => act(session, () => interruptChat(session.id))}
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
                        onClick={() => act(session, () => stopChat(session.id), { whileLive: true })}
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
              {/* The row's own outcome, in a slot under it that eases open,
                  so the rows below move down smoothly instead of jumping. */}
              <MotionFold open={Boolean(note)}>
                {note && (
                  <p className="cv-team-note" role="status" style={depth > 1 ? { marginInlineStart: 37 + (depth - 1) * 16 } : undefined}>
                    {note}
                  </p>
                )}
              </MotionFold>
              </Fragment>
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
