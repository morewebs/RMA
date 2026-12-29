import { useState } from 'react'
import { ArrowRight, DotsThree, GitBranch, Question, StopCircle, WarningCircle, XCircle } from '@phosphor-icons/react'
import { HarnessMark } from './brand-marks.jsx'
import { harnessLabel } from './harness-names.js'
import ContextMenu from './ContextMenu.jsx'
import MotionFold from './MotionFold.jsx'
import { nameOf } from './team.js'

/// A worker's state as a shape, so a column of them reads at a glance and
/// without colour: a turning arc works, a filled mark needs you, a square in a
/// ring is stopped, a cross failed. An idle one has none, as in the sidebar.
function StateMark({ status, asks }) {
  if (status === 'working' || status === 'starting') {
    return (
      <svg className="cv-team-spin" viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
        <circle cx="8" cy="8" r="5.75" />
        <circle cx="8" cy="8" r="5.75" pathLength="100" strokeDasharray="28 72" />
      </svg>
    )
  }
  if (status === 'waiting') {
    const Icon = asks === 'Answer' ? Question : WarningCircle
    return <Icon size={16} weight="fill" aria-hidden="true" />
  }
  if (status === 'failed') return <XCircle size={16} weight="fill" aria-hidden="true" />
  if (status === 'stopped') return <StopCircle size={16} aria-hidden="true" />
  return null
}

/// One worker: its App, its name and one status column, on one line. `machine`
/// names where it runs when that is not where its lead does. What it
/// asks unfolds in full under the name. The actions lie over the status in room
/// the row always keeps, so pointing at a row never re-cuts its name. Without a
/// pointer they are a menu.
export default function WorkerRow({ session, depth, line, actions, note, machine = null, privacy, onOpen }) {
  const [menu, setMenu] = useState(null)
  const name = nameOf(session)
  const branch = session.parent?.worktree_branch
  const status = [line.text, branch && `worktree branch ${branch}`].filter(Boolean).join(', ')
  return (
    <div className="cv-team-item" role="listitem" data-worker={session.id} data-state={session.status}
      style={{ '--cv-team-depth': Math.min(depth, 4) - 1, '--cv-team-actions': actions.length }}>
      <div className="cv-team-row">
        <span className="cv-team-app" role="img" aria-label={`App: ${harnessLabel(session.harness)}`} title={harnessLabel(session.harness)}>
          <HarnessMark harness={session.harness} size={16} />
        </span>
        {/* The name's button covers the whole row; the others sit above it. */}
        <span className="cv-team-who">
          <button type="button" className="cv-team-name pv" onClick={onOpen}
            title={privacy ? 'Open beside this chat' : `Open ${name} beside this chat`}>
            {name}
          </button>
          {machine && <span className="cv-team-place pv">on {machine}</span>}
        </span>
        <span className="cv-team-state" title={privacy && line.own ? 'Waiting for you' : status}>
          {branch && <GitBranch size={13} aria-hidden="true" />}
          {line.age && <span aria-hidden="true">{line.age}</span>}
          {session.status !== 'idle' && <span key={session.status} className="cv-team-mark"><StateMark status={session.status} asks={line.action} /></span>}
          <span className="cv-team-a11y">{line.action ? 'Waiting for you' : status}</span>
        </span>
        {actions.length > 0 && <>
          <div className="cv-team-actions">
            {actions.map(({ label, title, icon, run }) => (
              <button key={label} type="button" className="cv-team-btn" aria-label={label} title={title} onClick={run}>{icon}</button>
            ))}
          </div>
          <button type="button" className="cv-team-menu" aria-label={privacy ? 'Worker actions' : `Actions for ${name}`}
            aria-haspopup="menu" aria-expanded={Boolean(menu)} onClick={(event) => setMenu(menu ? null : event.currentTarget)}>
            <DotsThree size={20} weight="bold" aria-hidden="true" />
          </button>
        </>}
      </div>
      {menu && <ContextMenu anchor={menu} label="Worker actions" onClose={() => setMenu(null)}
        items={actions.map(({ label, icon, run }) => ({ label, icon, onSelect: () => run({ currentTarget: menu }) }))} />}
      <MotionFold open={Boolean(line.action)}>
        {line.action && (
          <div className="cv-team-ask">
            <p className={line.own ? 'pv' : undefined}>{line.text}</p>
            <button type="button" onClick={onOpen} aria-label={privacy ? line.action : `${line.action} ${name}`}>
              {line.action}
              <ArrowRight size={12} weight="bold" aria-hidden="true" />
            </button>
            {line.more > 0 && <span>{line.more} more after this</span>}
          </div>
        )}
      </MotionFold>
      {/* The row's own outcome, in a slot under it that eases open, so the
          rows below move down smoothly instead of jumping. */}
      <MotionFold open={Boolean(note)}>
        {note && <p className="cv-team-note" role="status">{note}</p>}
      </MotionFold>
    </div>
  )
}
