import LoadingIndicator from './LoadingIndicator.jsx'
import MotionFold from './MotionFold.jsx'
import PickerMenu from './PickerMenu.jsx'
import TeamPeople from './TeamPeople.jsx'
import TeamApps from './TeamApps.jsx'
import TeamSettings from './TeamSettings.jsx'
import { useEffect, useId, useRef, useState } from 'react'
import { CaretDown, Plus, SignIn, Ticket, UsersThree } from '@phosphor-icons/react'
import { initials, standing, teamHue, teamsProblem } from './cloud-teams.js'
import { useTeamDetail } from './use-team.js'
import { followSelection } from './surface-motion.js'
import './cloud-teams.css'
import './panels.css'

export { useTeams } from './use-team.js'

export function Mark({ name, hueKey, small = false }) {
  return (
    <span className={small ? 'teams-mark is-small' : 'teams-mark'} style={{ '--tm-hue': teamHue(hueKey) }} aria-hidden="true">
      {initials(name)}
    </span>
  )
}

const people = (count) => `${count} ${count === 1 ? 'member' : 'members'}`

// Teams that are waiting for you: an invite to your verified email, or a
// team open to your company's domain. One press joins, no code to copy.
function Offers({ invites, joinable, request, onJoined }) {
  const id = useId()
  const [pending, setPending] = useState(null)
  const [problem, setProblem] = useState(null)
  const rows = [
    ...invites.map((row) => ({
      key: 'invite:' + row.id, team: row.team_id, name: row.team_name, count: row.member_count,
      line: `Invited you as ${row.role === 'admin' ? 'an admin' : `a ${row.role}`}`, body: { invite_id: row.id },
    })),
    ...joinable.map((row) => ({
      key: 'domain:' + row.id, team: row.id, name: row.name, count: row.member_count,
      line: `Open to everyone at ${row.domain}`, body: { team_id: row.id },
    })),
  ]
  const join = async (row) => {
    if (pending) return
    setPending(row.key)
    setProblem(null)
    try {
      const team = await request('POST', '/invites/accept', row.body)
      onJoined(team?.id ?? row.team)
    } catch (reason) {
      setProblem({ key: row.key, text: teamsProblem(reason) })
    } finally {
      setPending(null)
    }
  }
  return (
    <section className="teams-offers" aria-labelledby={id}>
      <h2 id={id}>Waiting for you</h2>
      <ul>
        {rows.map((row) => (
          <li key={row.key}>
            <Mark name={row.name} hueKey={row.team} small />
            <div className="teams-offer-text">
              <strong className="pv">{row.name}</strong>
              <small>{row.line}{Number.isFinite(row.count) ? `, ${people(row.count)}` : ''}</small>
              {problem?.key === row.key && <small className="is-problem" role="alert">{problem.text}</small>}
            </div>
            <button type="button" className="teams-btn is-primary" disabled={Boolean(pending)} onClick={() => join(row)}>
              {pending === row.key ? 'Joining...' : 'Join'}
            </button>
          </li>
        ))}
      </ul>
    </section>
  )
}

function TeamSwitcher({ team, name, teams, onSelect, headingId }) {
  const [open, setOpen] = useState(false)
  if (teams.length < 2) {
    return (
      <div className="teams-switcher is-single">
        <Mark name={name} hueKey={team.id} />
        <h2 id={headingId} className="pv">{name}</h2>
      </div>
    )
  }
  return (
    <div className="teams-switcher">
      <button type="button" className="teams-switcher-btn" aria-haspopup="listbox" aria-expanded={open} data-picker="team"
        aria-label={`Team: ${name}. Switch team`} onClick={() => setOpen((value) => !value)}>
        <Mark name={name} hueKey={team.id} />
        <h2 id={headingId} className="pv">{name}</h2>
        <CaretDown size={14} weight="bold" aria-hidden="true" />
      </button>
      {open && (
        <PickerMenu label="Your teams" searchPlaceholder={`Search ${teams.length} teams`} items={teams} selectedId={team.id} portal
          renderIcon={(item) => <Mark name={item.name} hueKey={item.id} small />}
          renderTrailing={(item) => Number.isFinite(item.member_count) ? <span className="teams-picker-count">{item.member_count}</span> : null}
          onClose={() => setOpen(false)} onChoose={(id) => {
            onSelect(id)
            setOpen(false)
          }} />
      )}
    </div>
  )
}

const TABS = [['people', 'People'], ['apps', 'Apps'], ['settings', 'Settings']]

function Team({ team, teams, onSelect, request, self, reload, harnesses, renderApps }) {
  const id = useId()
  const { path, detail, problem, refresh, retry } = useTeamDetail(request, team.id, `${team.role}:${team.member_count ?? ''}`)
  const [tab, setTab] = useState('people')
  const tabRefs = useRef({})
  const body = useRef(null)
  const held = useRef(0)
  const [shown, setShown] = useState(path)
  // Another team keeps this one's height until its people arrive, so the
  // page below does not jump while it loads.
  if (shown !== path) {
    held.current = body.current?.offsetHeight ?? 0
    setShown(path)
  }
  if (detail) held.current = 0
  const myRole = detail?.role ?? team.role
  const name = detail?.name ?? team.name
  const count = detail?.member_count ?? detail?.members?.length ?? team.member_count
  const move = (event, index) => {
    const step = event.key === 'ArrowRight' ? 1 : event.key === 'ArrowLeft' ? -1 : 0
    const to = event.key === 'Home' ? 0 : event.key === 'End' ? TABS.length - 1 : (index + step + TABS.length) % TABS.length
    if (!step && event.key !== 'Home' && event.key !== 'End') return
    event.preventDefault()
    setTab(TABS[to][0])
    tabRefs.current[TABS[to][0]]?.focus()
  }
  return (
    <section className="teams-team" style={{ '--tm-hue': teamHue(team.id) }} aria-labelledby={id + '-name'}>
      <header className="teams-team-head">
        <TeamSwitcher team={team} name={name} teams={teams} onSelect={onSelect} headingId={id + '-name'} />
        <p className="teams-team-meta">
          {Number.isFinite(count) && <span>{people(count)}</span>}
          {standing(myRole) && <span className="teams-standing">{standing(myRole)}</span>}
        </p>
      </header>
      <div className="teams-tabs" role="tablist" aria-label={`${name} sections`} onClickCapture={followSelection}>
        {TABS.map(([key, label], index) => (
          <button key={key} type="button" role="tab" id={`${id}-tab-${key}`} aria-controls={`${id}-panel`}
            aria-selected={tab === key} tabIndex={tab === key ? 0 : -1} ref={(node) => { tabRefs.current[key] = node }}
            onClick={() => setTab(key)} onKeyDown={(event) => move(event, index)}>
            {label}
            {key === 'people' && Number.isFinite(count) && <span className="teams-tab-count">{count}</span>}
          </button>
        ))}
      </div>
      <div ref={body} className="teams-tabpanel" role="tabpanel" id={`${id}-panel`} aria-labelledby={`${id}-tab-${tab}`}
        aria-busy={!detail && !problem} style={!detail && held.current ? { minHeight: held.current } : undefined}>
        {problem ? (
          <div className="teams-problem" role="alert">
            <p>{problem}</p>
            <button type="button" className="teams-btn" onClick={retry}>Retry</button>
          </div>
        ) : !detail ? (
          <LoadingIndicator skeleton label="Loading team" />
        ) : tab === 'people' ? (
          <TeamPeople detail={detail} path={path} request={request} self={self} refresh={refresh} reload={reload} />
        ) : tab === 'apps' ? (
          <TeamApps detail={detail} path={path} request={request} refresh={refresh} reload={reload} harnesses={harnesses} renderApps={renderApps} />
        ) : (
          <TeamSettings detail={detail} path={path} request={request} self={self} refresh={refresh} reload={reload} />
        )}
      </div>
    </section>
  )
}

/**
 * Teams, in one place: the teams waiting for you, each team's people, how it
 * signs in to Apps, and its settings. `renderApps` draws this machine's App
 * manager where the host has one; the web door has none.
 */
export default function TeamsView({ directory, email, signedIn, onAccount, headingId, harnesses = null, renderApps = null }) {
  const id = useId()
  const [form, setForm] = useState(null)
  const [value, setValue] = useState('')
  const [pending, setPending] = useState(false)
  const [error, setError] = useState('')
  const createId = useRef(null)
  const formField = useRef(null)
  const { state, teams, invites, joinable, request, reload, selected, selectTeam } = directory
  useEffect(() => { if (form) formField.current?.focus() }, [form])
  const show = (next) => {
    createId.current = null
    setError('')
    setValue('')
    setForm(next)
  }
  const joined = (teamId) => {
    if (teamId) selectTeam(teamId)
    reload()
  }
  const submit = async (event) => {
    event.preventDefault()
    if (!value.trim() || pending) return
    setError('')
    setPending(true)
    try {
      if (form === 'create') createId.current ??= globalThis.crypto?.randomUUID?.()
      const team = form === 'create'
        ? await request('POST', '', { name: value.trim(), request_id: createId.current })
        : await request('POST', '/invites/accept', { code: value.trim() })
      show(null)
      joined(team?.id)
    } catch (reason) {
      setError(teamsProblem(reason))
      if (form === 'join') reload()
    } finally {
      setPending(false)
    }
  }
  const ready = signedIn && state && !state.error
  const creating = form === 'create'
  const toggle = (next) => show(form === next ? null : next)
  const waiting = invites.length + joinable.length > 0

  return (
    <div className="panel teams-panel">
      <div className="teams-content">
        <header className="teams-head">
          <div>
            <h1 id={headingId}>Teams</h1>
            <p>Your teams in one place: who is on them, how they sign in to Apps, and who can join.</p>
          </div>
          {signedIn && (
            <div className="teams-head-actions">
              <button type="button" className="teams-btn" aria-expanded={form === 'join'} disabled={pending || !ready} onClick={() => toggle('join')}>
                <Ticket size={15} aria-hidden="true" />Join with code
              </button>
              <button type="button" className="teams-btn is-primary" aria-expanded={creating} disabled={pending || !ready} onClick={() => toggle('create')}>
                <Plus size={15} weight="bold" aria-hidden="true" />New team
              </button>
            </div>
          )}
        </header>

        {ready && (
          <MotionFold open={!!form}>
            <form className="teams-start" onSubmit={submit}>
              <label htmlFor={id + '-field'}>{creating ? 'Team name' : 'Invite code'}</label>
              <div className="teams-start-row">
                <input ref={formField} id={id + '-field'} className="teams-field" value={value} required disabled={pending} maxLength={80} autoComplete="off" spellCheck={creating}
                  placeholder={creating ? 'Design, Platform, Weekend project...' : 'Paste the code you were sent'}
                  aria-describedby={id + '-hint'} onChange={(event) => { createId.current = null; setValue(event.target.value) }} />
                <button type="submit" className="teams-btn is-primary" disabled={pending}>{pending ? (creating ? 'Creating...' : 'Joining...') : creating ? 'Create team' : 'Join team'}</button>
                <button type="button" className="teams-btn is-quiet" onClick={() => show(null)}>Cancel</button>
              </div>
              <p id={id + '-hint'} className={error ? 'teams-start-hint is-problem' : 'teams-start-hint'} role={error ? 'alert' : undefined}>
                {error || (creating ? 'You’ll own it, and can invite people right away.' : 'A code works once, with the email it was sent to.')}
              </p>
            </form>
          </MotionFold>
        )}

        {ready && (
          <MotionFold open={waiting}>
            <Offers invites={invites} joinable={joinable} request={request} onJoined={joined} />
          </MotionFold>
        )}

        {!signedIn ? (
          <section className="teams-blank" aria-labelledby={id + '-blank'}>
            <span className="teams-blank-icon"><SignIn size={22} aria-hidden="true" /></span>
            <h2 id={id + '-blank'}>Sign in to use Teams</h2>
            <p>Use your own RMA account to start a team or accept an invite.</p>
            {onAccount && <button type="button" className="teams-btn is-primary" onClick={onAccount}>Open Account</button>}
          </section>
        ) : !state ? (
          <LoadingIndicator skeleton label="Loading your teams" />
        ) : state.error ? (
          <div className="teams-problem" role="status">
            <p>{state.error}</p>
            <button type="button" className="teams-btn" onClick={reload}>Retry</button>
          </div>
        ) : !selected ? (
          !waiting && (
            <section className="teams-blank" aria-labelledby={id + '-blank'}>
              <span className="teams-blank-icon"><UsersThree size={22} aria-hidden="true" /></span>
              <h2 id={id + '-blank'}>You’re not on a team yet</h2>
              <p>Start one with New team and invite the people you work with. Invitations sent to your email show up here.</p>
            </section>
          )
        ) : (
          <Team team={selected} teams={teams} onSelect={selectTeam} request={request} self={email} reload={reload}
            harnesses={harnesses} renderApps={renderApps} />
        )}
      </div>
    </div>
  )
}
