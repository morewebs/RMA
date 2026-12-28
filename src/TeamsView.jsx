import LoadingIndicator from './LoadingIndicator.jsx'
import MotionFold from './MotionFold.jsx'
import PickerMenu from './PickerMenu.jsx'
import TeamPeople from './TeamPeople.jsx'
import TeamApps from './TeamApps.jsx'
import TeamSettings from './TeamSettings.jsx'
import { useEffect, useId, useRef, useState, useSyncExternalStore } from 'react'
import { CaretDown, Check, DownloadSimple, Plus, Ticket, UserPlus, X } from '@phosphor-icons/react'
import {
  DEFAULT_SORT, csvFileName, initials, rosterCsv, rosterRows, setupSteps, sortRoster, standing, teamHue, teamsProblem,
} from './cloud-teams.js'
import { useTeamDetail } from './use-team.js'
import { useCloudSignIn } from './use-cloud-sign-in.js'
import CloudSignInLink from './CloudSignInLink.jsx'
import { isMobile } from './platform.js'
import { followSelection } from './surface-motion.js'
import { PhoneAction } from './phone/PhoneHeader.jsx'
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
const OFFERS_SHOWN = 3

// In a short window the offers fold to their heading line, which still says
// how many are waiting, so the team below is not pushed to the window's foot.
const SHORT_WINDOW_QUERY = '(max-height: 760px)'
const watchShortWindow = (change) => {
  const media = window.matchMedia(SHORT_WINDOW_QUERY)
  media.addEventListener('change', change)
  return () => media.removeEventListener('change', change)
}
const useShortWindow = () =>
  useSyncExternalStore(watchShortWindow, () => window.matchMedia(SHORT_WINDOW_QUERY).matches, () => false)

export function Offers({ invites, joinable, request, onJoined, short = false }) {
  const id = useId()
  const listId = useId()
  const [unfolded, setUnfolded] = useState(false)
  const folded = short && !unfolded
  const [pending, setPending] = useState(null)
  const [problem, setProblem] = useState(null)
  const [everyOffer, setEveryOffer] = useState(false)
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
    <section className="teams-offers" aria-labelledby={id} data-short={short || undefined}>
      <h2 id={id}>
        {short ? (
          <button type="button" className="teams-offers-toggle" aria-expanded={!folded} aria-controls={listId}
            onClick={() => setUnfolded((open) => !open)}>
            Waiting for you<span className="teams-count">{rows.length}</span>
            <CaretDown className="teams-offers-caret" size={13} weight="bold" aria-hidden="true" />
          </button>
        ) : (
          <>Waiting for you<span className="teams-count">{rows.length}</span></>
        )}
      </h2>
      <MotionFold open={!folded} id={listId}>
      <ul>
        {(everyOffer ? rows : rows.slice(0, OFFERS_SHOWN)).map((row) => (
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
      {rows.length > OFFERS_SHOWN && (
        <button type="button" className="teams-btn is-quiet teams-offers-more" aria-expanded={everyOffer} onClick={() => setEveryOffer((open) => !open)}>
          {everyOffer ? 'Show fewer' : `Show ${rows.length - OFFERS_SHOWN} more`}
        </button>
      )}
      </MotionFold>
    </section>
  )
}

// A new team's two steps: people, and word on how it signs in to Apps. It
// shows only to the people who can do them, folds away once both are done,
// and stays hidden on this device once dismissed.
const STEPS = {
  invite: { title: 'Invite your team', hint: 'Paste a list of emails, or drop a CSV file from your directory.', action: 'Invite people' },
  apps: { title: 'Say how the team signs in to Apps', hint: 'A company plan, a gateway, Bedrock or Vertex. People sign in on their own machines.', action: 'Add App' },
}
const hiddenKey = (teamId) => 'rma.teams.setup-hidden.' + teamId

function SetupGuide({ teamId, detail, onStep }) {
  const id = useId()
  const steps = setupSteps(detail)
  const done = steps.filter((step) => step.done).length
  const complete = done === steps.length
  const [hidden, setHidden] = useState(() => {
    try {
      return globalThis.localStorage?.getItem(hiddenKey(teamId)) === '1'
    } catch {
      return false
    }
  })
  // A team that was already set up never shows it; one finished here keeps
  // it a moment, so the last check is seen before it folds away.
  const [needed] = useState(!complete)
  const [finished, setFinished] = useState(false)
  // It arrives with the team, after the rows took the skeleton's place, and
  // unfolds above them rather than landing on top of where they were.
  const [arrived, setArrived] = useState(false)
  useEffect(() => {
    const frame = requestAnimationFrame(() => setArrived(true))
    return () => cancelAnimationFrame(frame)
  }, [])
  useEffect(() => {
    if (!complete || !needed) return undefined
    const timer = setTimeout(() => setFinished(true), 1200)
    return () => clearTimeout(timer)
  }, [complete, needed])
  const hide = () => {
    setHidden(true)
    try {
      globalThis.localStorage?.setItem(hiddenKey(teamId), '1')
    } catch {
      // Hidden for this visit only.
    }
  }
  return (
    <MotionFold open={arrived && needed && !hidden && !finished}>
      <section className="teams-setup" aria-labelledby={id}>
        <div className="teams-setup-head">
          <h3 id={id}>Set up <span className="pv">{detail.name}</span></h3>
          <span className="teams-setup-progress" aria-label={`${done} of ${steps.length} steps done`}>
            <span className="teams-setup-meter" aria-hidden="true">
              {steps.map((step) => <span key={step.key} data-done={step.done || undefined} />)}
            </span>
            {done} of {steps.length} done
          </span>
          <button type="button" className="teams-icon-btn" aria-label="Hide setup" title="Hide" onClick={hide}><X size={15} aria-hidden="true" /></button>
        </div>
        <ul>
          {steps.map((step) => (
            <li key={step.key} data-done={step.done || undefined}>
              <span className="teams-setup-check" aria-hidden="true"><Check size={11} weight="bold" /></span>
              <div>
                <strong>{STEPS[step.key].title}</strong>
                <small>{step.done ? 'Done' : STEPS[step.key].hint}</small>
              </div>
              {!step.done && <button type="button" className="teams-btn" onClick={() => onStep(step.key)}>{STEPS[step.key].action}</button>}
            </li>
          ))}
        </ul>
      </section>
    </MotionFold>
  )
}

// The roster's own shape while a team loads, so the rows that arrive land
// where the placeholders were.
function RosterSkeleton() {
  return (
    <div className="teams-skeleton" role="status" aria-label="Loading team">
      <span className="skeleton-shape teams-skeleton-bar" />
      {Array.from({ length: 8 }, (_, index) => (
        <span key={index} className="teams-skeleton-row"><i className="skeleton-shape" /><i className="skeleton-shape" /><i className="skeleton-shape" /></span>
      ))}
    </div>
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

// Everyone on the team and everyone invited, whatever the filter, in the
// roster's default order, as a file the browser saves.
function exportRoster(detail) {
  const link = document.createElement('a')
  link.href = `data:text/csv;charset=utf-8,${encodeURIComponent('\ufeff' + rosterCsv(sortRoster(rosterRows(detail), DEFAULT_SORT)))}`
  link.download = csvFileName(detail.name)
  document.body.appendChild(link)
  link.click()
  link.remove()
}

function Team({ team, teams, onSelect, request, self, reload, harnesses, renderApps }) {
  const id = useId()
  const { path, detail, problem, refresh, retry } = useTeamDetail(request, team.id, `${team.role}:${team.member_count ?? ''}`)
  const [tab, setTab] = useState('people')
  // The tab row carries each tab's main action. Apps opens its form through
  // a one-shot ask the tab clears; People's invite form is held here so its
  // button can say whether it is open.
  const [asked, setAsked] = useState(null)
  const [inviting, setInviting] = useState(false)
  const [inviteFocus, setInviteFocus] = useState(0)
  const tabRefs = useRef({})
  const body = useRef(null)
  const held = useRef(0)
  const [shown, setShown] = useState(path)
  // Another team keeps this one's height until its people arrive, so the
  // page below does not jump while it loads.
  if (shown !== path) {
    held.current = body.current?.offsetHeight ?? 0
    setShown(path)
    setInviting(false)
  }
  if (detail) held.current = 0
  const myRole = detail?.role ?? team.role
  const name = detail?.name ?? team.name
  const count = detail?.member_count ?? detail?.members?.length ?? team.member_count
  const manager = myRole === 'owner' || myRole === 'admin'
  const step = (key) => {
    if (key === 'invite') {
      setTab('people')
      setInviting(true)
      setInviteFocus((n) => n + 1)
    } else {
      setTab('apps')
      setAsked('apps')
    }
  }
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
      <div className="teams-tabbar">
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
        {detail && manager && tab === 'people' && (
          <div className="teams-tab-actions">
            <button type="button" className="teams-btn teams-export" aria-label="Export" onClick={() => exportRoster(detail)}
              title="Download everyone on the team as a CSV file">
              <DownloadSimple size={15} aria-hidden="true" /><span className="teams-btn-label">Export</span>
            </button>
            <button type="button" className="teams-btn is-primary teams-invite-btn" aria-label="Invite people" aria-expanded={inviting}
              onClick={() => setInviting((open) => !open)}>
              <UserPlus size={15} aria-hidden="true" /><span className="teams-btn-label">Invite<span className="teams-btn-more"> people</span></span>
            </button>
          </div>
        )}
        {detail && manager && tab === 'apps' && (
          <div className="teams-tab-actions">
            <button type="button" className="teams-btn" onClick={() => setAsked('apps')}>
              <Plus size={14} weight="bold" aria-hidden="true" />Add App
            </button>
          </div>
        )}
      </div>
      <div ref={body} className="teams-tabpanel" role="tabpanel" id={`${id}-panel`} aria-labelledby={`${id}-tab-${tab}`}
        aria-busy={!detail && !problem} style={!detail && held.current ? { minHeight: held.current } : undefined}>
        {problem ? (
          <div className="teams-problem" role="alert">
            <p>{problem}</p>
            <button type="button" className="teams-btn" onClick={retry}>Retry</button>
          </div>
        ) : !detail ? (
          <RosterSkeleton />
        ) : (
          <>
            {manager && <SetupGuide key={team.id} teamId={team.id} detail={detail} onStep={step} />}
            {tab === 'people' ? (
              <TeamPeople detail={detail} path={path} request={request} self={self} refresh={refresh} reload={reload}
                inviting={inviting} onInviting={setInviting} inviteFocus={inviteFocus} />
            ) : tab === 'apps' ? (
              <TeamApps detail={detail} path={path} request={request} refresh={refresh} reload={reload} harnesses={harnesses} renderApps={renderApps}
                askAdd={asked === 'apps'} onAsked={() => setAsked(null)} />
            ) : (
              <TeamSettings detail={detail} path={path} request={request} self={self} refresh={refresh} reload={reload} />
            )}
          </>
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
// Teams works through the Cloud account, so its signed-out page starts that
// sign-in on the spot, the way Account's row does, rather than sending the
// person to Account to press the same button there. `ended` is a computer that
// is still connected, whose account sign-in the server no longer accepts.
function TeamsSignIn({ headingId, ended = false }) {
  const signIn = useCloudSignIn()
  const body = signIn.guidance ? signIn.guidance
    : signIn.signingIn ? (isMobile
      ? "The sign-in page is open. Authorize RMA and you'll come straight back here."
      : "moreweb's sign-in page is open in your browser. Come back once it says you're signed in.")
    : ended ? `This ${isMobile ? 'phone' : 'computer'} is still connected and your chats still sync, but your account sign-in ended.`
    : 'Use your own RMA account to start a team or accept an invite.'
  const alert = signIn.alertFor(body)
  return (
    <section className="teams-blank" aria-labelledby={headingId}>
      <h2 id={headingId}>{ended ? 'Sign in again to use Teams' : 'Sign in to use Teams'}</h2>
      <p>{body}</p>
      {alert && <p className="teams-blank-alert is-problem" role="alert">{alert}</p>}
      {signIn.link && <div className="teams-blank-link"><CloudSignInLink link={signIn.link} inRow /></div>}
      <div className="teams-blank-actions">
        {signIn.signingIn ? (
          <>
            <button type="button" className="teams-btn is-primary" onClick={signIn.open} disabled={signIn.busy}>Open browser</button>
            <button type="button" className="teams-btn" onClick={signIn.copy} disabled={signIn.busy}>{signIn.copied ? 'Link copied' : 'Copy link'}</button>
            <button type="button" className="teams-btn is-quiet" onClick={signIn.cancel}>Cancel</button>
          </>
        ) : (
          <button type="button" className="teams-btn is-primary" onClick={signIn.start} disabled={signIn.busy || !signIn.ready}
            title={signIn.ready ? undefined : 'The console is not connected to its daemon yet, so sign-in cannot start'}>
            {ended || signIn.again ? 'Sign in again' : 'Sign in'}
          </button>
        )}
      </div>
    </section>
  )
}

export default function TeamsView({ directory, email, signedIn: inCloud, signInEnded = false, headingId, harnesses = null, renderApps = null }) {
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
  const signedIn = inCloud && !signInEnded
  const ready = signedIn && state && !state.error
  const creating = form === 'create'
  const toggle = (next) => show(form === next ? null : next)
  const waiting = invites.length + joinable.length > 0
  const shortWindow = useShortWindow()

  return (
    <div className="panel teams-panel">
      <div className="teams-content">
        {signedIn && <>
          <PhoneAction icon={Ticket} label="Join with code" aria-expanded={form === 'join'} disabled={pending || !ready} onClick={() => toggle('join')} />
          <PhoneAction icon={Plus} label="New team" aria-expanded={creating} disabled={pending || !ready} onClick={() => toggle('create')} />
        </>}
        <header className="teams-head" data-page-head="">
          <div>
            <h1 id={headingId}>Teams</h1>
            <p>Who is on your teams, how they sign in to Apps, and who can join.</p>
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
            <Offers invites={invites} joinable={joinable} request={request} onJoined={joined} short={shortWindow} />
          </MotionFold>
        )}

        {!signedIn ? (
          <TeamsSignIn headingId={id + '-blank'} ended={signInEnded} />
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
