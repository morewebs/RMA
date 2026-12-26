import { Fragment, useEffect, useRef } from 'react'
import { X } from '@phosphor-icons/react'
import { useConsole } from './state/console.jsx'
import { useBack } from './use-back.js'
import { useDialog } from './dialog-focus.js'
import MotionFold from './MotionFold.jsx'
import { descendantsOf, isAlive } from './team.js'
import { namedWorkers, teardownLine } from './team-teardown.js'
import './devices.css'
import './panels.css'
import './contextmenu.css'

// A chat that has workers is being archived or deleted: what becomes of
// them is the user's call, asked once, in place, wherever the click came
// from (the sidebar, a pane's menu, Settings, the chat's own header). Esc,
// the backdrop and X close it like the other modals - and mean "never mind".
// The dialog plumbing (focus, Tab kept inside, the Esc layer) is shared; see
// dialog-focus.js.
//
// "Stop and archive all" and "Delete all" keep it open while they work: the
// slot under the question says what is happening, then names each chat that
// did not go and why (team-teardown.js). The slot is a fold, so the dialog is
// eased to its new height rather than jumping. While the work runs it cannot
// be closed, since closing would hide the outcome; once it has said what did
// not go, one Close ends it.
export default function LeadWorkersModal() {
  const { teamAsk } = useConsole()
  return teamAsk ? <Asking ask={teamAsk} /> : null
}

function Asking({ ask }) {
  const { answerTeamAsk, sessions, chats } = useConsole()
  const working = ask.phase === 'working'
  const done = ask.phase === 'done'
  const cancel = () => {
    if (!working) answerTeamAsk(null)
  }
  useBack(true, cancel)
  const panelRef = useRef(null)
  useDialog(panelRef, cancel)
  // The outcome takes the focus with its one way out.
  const closeRef = useRef(null)
  useEffect(() => {
    if (done) closeRef.current?.focus({ preventScroll: true })
  }, [done])

  const team = descendantsOf(sessions, ask.id)
  const running = team.filter(({ session }) => isAlive(session)).length
  const title = chats[ask.id]?.title ?? sessions.find((s) => s.id === ask.id)?.title ?? 'This chat'
  const workers = `${team.length} worker${team.length === 1 ? '' : 's'}`
  const archive = ask.action === 'archive'
  const { names, more } = namedWorkers(team)
  const synced = Boolean(sessions.find((s) => s.id === ask.id)?.executor)
  const failures = ask.failures ?? []

  return (
    <div
      className="dv-modal-backdrop"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) cancel()
      }}
    >
      <div
        className="dv-modal"
        ref={panelRef}
        tabIndex={-1}
        role="dialog"
        aria-modal="true"
        aria-label={archive ? 'Archive with its workers' : 'Delete with its workers'}
      >
        <div className="dv-modal-head">
          <h2 className="dv-modal-title">{archive ? 'Archive with its workers?' : 'Delete with its workers?'}</h2>
          <button className="dv-modal-close" onClick={cancel} title="Close" disabled={working}>
            <X size={14} weight="bold" />
          </button>
        </div>
        <p className="dv-modal-hint">
          <strong className="pv">{title}</strong> has {workers}
          {running > 0 ? `, ${running} still running` : ''}:{' '}
          {names.map((name, i) => (
            <Fragment key={i}>{i > 0 && (more === 0 && i === names.length - 1 ? ' and ' : ', ')}<span className="pv">{name}</span></Fragment>
          ))}
          {more > 0 ? ` and ${more} more` : ''}.{' '}
          {archive
            ? 'Its workers are other chats this chat started. Archiving hides a chat on this computer; it keeps running.'
            : 'Its workers are other chats this chat started. They keep running unless you delete them too.'}
        </p>
        {!archive && (
          <p className="dv-modal-hint">
            {synced
              ? 'A deleted chat goes from every device it is synced to.'
              : "Only RMA's copy of a deleted chat goes."}{' '}
            The Apps&apos; own history and your project&apos;s files stay. This can&apos;t be undone.
          </p>
        )}
        <MotionFold open={working || done}>
          {(working || done) && (
            <div className="ctx-modal-status" role="status">
              {/* The chat itself goes with its team, so it is counted. */}
              <p className="ctx-modal-status-line">{teardownLine(ask, team.length + 1)}</p>
              {done && failures.length > 0 && (
                <ul className="ctx-modal-failures">
                  {failures.map((failure) => (
                    <li key={failure.id} className="ctx-modal-failure">
                      <span className="ctx-modal-failure-name pv">{failure.name}</span>
                      {failure.reason ? <span className="ctx-modal-failure-reason">{failure.reason}</span> : null}
                    </li>
                  ))}
                </ul>
              )}
            </div>
          )}
        </MotionFold>
        <div className="ctx-modal-actions">
          {done ? (
            <button ref={closeRef} type="button" className="pn-btn on" onClick={cancel}>
              Close
            </button>
          ) : (
            <>
              <button type="button" className="pn-btn" onClick={cancel} disabled={working}>
                Cancel
              </button>
              {archive ? (
                <>
                  <button type="button" className="pn-btn" onClick={() => answerTeamAsk('leave')} disabled={working}>
                    Archive this chat only
                  </button>
                  {(running > 0 || working) && (
                    <button type="button" className="pn-btn" onClick={() => answerTeamAsk('stop')} disabled={working}>
                      Stop and archive all
                    </button>
                  )}
                  <button type="button" className="pn-btn on" onClick={() => answerTeamAsk('with')} disabled={working}>
                    Archive all
                  </button>
                </>
              ) : (
                <>
                  <button type="button" className="pn-btn" onClick={() => answerTeamAsk('keep')} disabled={working}>
                    Delete this chat only
                  </button>
                  <button
                    type="button"
                    className="pn-btn pn-btn--danger"
                    onClick={() => answerTeamAsk('delete')}
                    disabled={working}
                  >
                    Delete all
                  </button>
                </>
              )}
            </>
          )}
        </div>
      </div>
    </div>
  )
}
