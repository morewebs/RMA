import LoadingIndicator from './LoadingIndicator.jsx'
import MotionFold from './MotionFold.jsx'
import PickerMenu from './PickerMenu.jsx'
import SharedChat from './SharedChat.jsx'
import TeamChats from './TeamChats.jsx'
import TeamPeople from './TeamPeople.jsx'
import TeamApps from './TeamApps.jsx'
import TeamSettings from './TeamSettings.jsx'
import { useEffect, useId, useRef, useState, useSyncExternalStore } from 'react'
import { createPortal } from 'react-dom'
import { CaretDown, Plus, Ticket } from '@phosphor-icons/react'
import { changeProblem, joinCode, teamsProblem } from './cloud-teams.js'
import { useTeamDetail, useTeamShares } from './use-team.js'
import { seg } from './shape.js'
import { sharedChatsChanged } from './share-chat.js'
import { useCloudSignIn } from './use-cloud-sign-in.js'
import CloudSignInLink from './CloudSignInLink.jsx'
import { isMobile } from './platform.js'
import { followSelection } from './surface-motion.js'
import { usePhoneHeader } from './phone/PhoneHeader.jsx'
import './cloud-teams.css'
import './panels.css'

export { useTeams } from './use-team.js'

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
      line: `${row.invited_by ? `${row.invited_by} invited you` : 'You’re invited'} as ${row.role === 'admin' ? 'an admin' : `a ${row.role}`}`, body: { invite_id: row.id },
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
            <div className="teams-offer-text">
              <strong className="pv">{row.name}</strong>
              <small>{row.line}{Number.isFinite(row.count) ? `, ${people(row.count)}` : ''}</small>
              {problem?.key === row.key && <small className="is-problem" role="alert">{problem.text}</small>}
            </div>
            <button type="button" className="teams-btn" disabled={Boolean(pending)} onClick={() => join(row)}>
              {pending === row.key ? 'Joining...' : 'Join'}
            </button>
          </li>
        ))}
      </ul>
      {rows.length > OFFERS_SHOWN && (
        <button type="button" className="teams-text-btn teams-offers-more" aria-expanded={everyOffer} onClick={() => setEveryOffer((open) => !open)}>
          {everyOffer ? 'Show fewer' : `Show ${rows.length - OFFERS_SHOWN} more`}
        </button>
      )}
      </MotionFold>
    </section>
  )
}

// An account from before RMA asked for proof of its email cannot send
// invitations by email, or be shown the ones waiting for it. A code sent to
// that address settles it here.
function VerifyEmail({ email, request, onVerified }) {
  const id = useId()
  const [sent, setSent] = useState(false)
  const [code, setCode] = useState('')
  const [pending, setPending] = useState(false)
  const [note, setNote] = useState(null)
  const field = useRef(null)
  useEffect(() => { if (sent) field.current?.focus() }, [sent])
  const perform = async (work) => {
    if (pending) return
    setPending(true)
    setNote(null)
    try {
      await work()
    } catch (reason) {
      setNote({ text: changeProblem(reason), problem: true })
    } finally {
      setPending(false)
    }
  }
  const send = () => perform(async () => {
    const answer = await request('POST', '/email', {})
    if (answer?.verified) return onVerified()
    if (sent) setNote({ text: 'New code sent.' })
    setSent(true)
  })
  const confirm = (event) => {
    event.preventDefault()
    if (code.trim()) perform(async () => {
      await request('POST', '/email/confirm', { code: code.trim() })
      onVerified()
    })
  }
  return (
    <section className="teams-verify" aria-label="Verify your email">
      <p>
        {sent ? <>Enter the code sent to <span className="pv">{email}</span>.</>
          : <>Verify <span className="pv">{email}</span> to send invitations by email and see the ones waiting for you.</>}
      </p>
      {sent ? (
        <form className="teams-line" onSubmit={confirm}>
          <input ref={field} className="teams-field teams-code" value={code} inputMode="numeric" autoComplete="one-time-code" maxLength={6}
            aria-label="Code from the email" aria-describedby={id} onChange={(event) => setCode(event.target.value)} />
          <button type="submit" className="teams-btn is-primary" disabled={pending || !code.trim()}>Verify</button>
          <button type="button" className="teams-text-btn" disabled={pending} onClick={send}>Send a new code</button>
        </form>
      ) : (
        <button type="button" className="teams-btn" disabled={pending} onClick={send}>{pending ? 'Sending...' : 'Verify email'}</button>
      )}
      {(sent || note) && <p id={id} className={note?.problem ? 'teams-hint is-problem' : 'teams-hint'} role="status">{note?.text}</p>}
    </section>
  )
}

// One field: a name starts a team, a code or link joins one.
const START = {
  create: { label: 'Name your team', action: 'Create team', busy: 'Creating...', hint: 'Next, you invite people by email or with a link.', limit: 80 },
  join: { label: 'Invitation code or link', action: 'Join team', busy: 'Joining...', hint: 'Paste what you were sent.', limit: 400 },
}

function StartTeam({ kind, request, onDone, onCancel, asked = false }) {
  const id = useId()
  const [value, setValue] = useState('')
  const [pending, setPending] = useState(false)
  const [error, setError] = useState('')
  const createId = useRef(null)
  const field = useRef(null)
  const words = START[kind]
  useEffect(() => { if (asked) field.current?.focus() }, [asked, kind])
  const submit = async (event) => {
    event.preventDefault()
    if (!value.trim() || pending) return
    setError('')
    setPending(true)
    try {
      // The same id on a retry, so a lost answer never makes a second team.
      if (kind === 'create') createId.current ??= globalThis.crypto?.randomUUID?.()
      const team = kind === 'create'
        ? await request('POST', '', { name: value.trim(), request_id: createId.current })
        : await request('POST', '/invites/accept', { code: joinCode(value) })
      onDone(team?.id, kind)
    } catch (reason) {
      setError(teamsProblem(reason))
    } finally {
      setPending(false)
    }
  }
  return (
    <form className="teams-start" onSubmit={submit}>
      <label className="teams-label" htmlFor={id}>{words.label}</label>
      <div className="teams-line">
        <input ref={field} id={id} className="teams-field" value={value} required disabled={pending} maxLength={words.limit} autoComplete="off"
          spellCheck={kind === 'create'} aria-describedby={id + '-hint'}
          onChange={(event) => { createId.current = null; setValue(event.target.value) }} />
        <button type="submit" className="teams-btn is-primary" disabled={pending}>{pending ? words.busy : words.action}</button>
        {onCancel && <button type="button" className="teams-text-btn" onClick={onCancel}>Cancel</button>}
      </div>
      <p id={id + '-hint'} className={error ? 'teams-hint is-problem' : 'teams-hint'} role={error ? 'alert' : undefined}>{error || words.hint}</p>
    </form>
  )
}

// The page's own shape while a team loads, so the rows that arrive land
// where the placeholders were.
function RosterSkeleton() {
  return (
    <div className="teams-skeleton" role="status" aria-label="Loading team">
      <span className="skeleton-shape teams-skeleton-bar" />
      {Array.from({ length: 3 }, (_, index) => (
        <span key={index} className="teams-skeleton-row"><i className="skeleton-shape" /><i className="skeleton-shape" /></span>
      ))}
    </div>
  )
}

// The team's name is the page's name, and opens the way to every other team.
// On a phone it stands in the one header.
const SEARCH_TEAMS = 8

function TeamSwitcher({ team, name, teams, news, canCreate, onSelect, onStart, headingId }) {
  const phone = usePhoneHeader()
  const [open, setOpen] = useState(false)
  const opener = useRef(null)
  const start = (kind) => {
    setOpen(false)
    onStart(kind)
  }
  const button = (
    <button ref={opener} type="button" className="teams-switch" aria-haspopup="listbox" aria-expanded={open} data-picker="team"
      title="Switch team" onClick={() => setOpen((value) => !value)}>
      <span className="pv">{name}</span><CaretDown size={14} weight="bold" aria-hidden="true" />
    </button>
  )
  return (
    <>
      {phone?.title ? createPortal(<h1 className="ph-name">{button}</h1>, phone.title)
        : <h1 id={headingId} className="teams-title">{button}</h1>}
      {open && (
        <PickerMenu label="Teams" searchPlaceholder={`Search ${teams.length} teams`} portal selectedId={team.id} opener={opener.current}
          items={teams.map((row) => ({ ...row, veiled: true, detail: news.includes(row.id) ? 'New chat' : undefined }))} hideSearch={teams.length <= SEARCH_TEAMS}
          footer={<>
            {canCreate && <button type="button" onClick={() => start('create')}><Plus size={14} aria-hidden="true" />New team</button>}
            <button type="button" onClick={() => start('join')}><Ticket size={14} aria-hidden="true" />Join with a code</button>
          </>}
          onClose={() => setOpen(false)} onChoose={(id) => {
            onSelect(id)
            setOpen(false)
          }} />
      )}
    </>
  )
}

const TABS = [['chats', 'Chats'], ['people', 'People'], ['apps', 'Apps'], ['settings', 'Settings']]

// A team opens on its chats. One with nobody else on it yet opens on inviting.
const firstTab = (team, fresh) => fresh || (team.member_count === 1 && !team.shared_at) ? 'people' : 'chats'

function Team({ team, fresh, request, self, reload, harnesses, renderApps, tab, setTab, shares, news, onOpen, onStop }) {
  const id = useId()
  const { path, detail, problem, refresh, retry } = useTeamDetail(request, team.id, `${team.role}:${team.member_count ?? ''}`)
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
    <section className="teams-team" aria-label={name}>
      {(detail ?? team).locked && <p className="teams-hint">This team is locked because its owner’s account does not include Teams.</p>}
      <div className="teams-tabs" role="tablist" aria-label={`${name} sections`} onClickCapture={followSelection}>
        {TABS.map(([key, label], index) => (
          <button key={key} type="button" role="tab" id={`${id}-tab-${key}`} aria-controls={`${id}-panel`}
            aria-selected={tab === key} tabIndex={tab === key ? 0 : -1} ref={(node) => { tabRefs.current[key] = node }}
            onClick={() => setTab(key)} onKeyDown={(event) => move(event, index)}>
            {label}
            {key === 'chats' && news && tab !== 'chats' && <span className="teams-new" role="img" aria-label="New" />}
            {key === 'people' && count > 1 && <span className="teams-count">{count}</span>}
          </button>
        ))}
      </div>
      <div ref={body} className="teams-tabpanel" role="tabpanel" id={`${id}-panel`} aria-labelledby={`${id}-tab-${tab}`}
        aria-busy={tab !== 'chats' && !detail && !problem} style={!detail && held.current ? { minHeight: held.current } : undefined}>
        {tab === 'chats' ? (
          <TeamChats key={path} team={team} shares={shares} onOpen={onOpen} onStop={onStop} />
        ) : problem ? (
          <div className="teams-problem" role="alert">
            <p>{problem}</p>
            <button type="button" className="teams-btn" onClick={retry}>Retry</button>
          </div>
        ) : !detail ? (
          <RosterSkeleton />
        ) : tab === 'people' ? (
          <TeamPeople key={path} detail={detail} path={path} request={request} self={self} refresh={refresh} reload={reload} fresh={fresh} />
        ) : tab === 'apps' ? (
          <TeamApps detail={detail} path={path} request={request} refresh={refresh} reload={reload} harnesses={harnesses} renderApps={renderApps} />
        ) : (
          <TeamSettings detail={detail} path={path} request={request} self={self} refresh={refresh} reload={reload} />
        )}
      </div>
    </section>
  )
}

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
      <h1 id={headingId}>{ended ? 'Sign in again to use Teams' : 'Sign in to use Teams'}</h1>
      <p>{body}</p>
      {alert && <p className="teams-blank-alert is-problem" role="alert">{alert}</p>}
      {signIn.link && <div className="teams-blank-link"><CloudSignInLink link={signIn.link} inRow /></div>}
      <div className="teams-blank-actions">
        {signIn.signingIn ? (
          <>
            <button type="button" className="teams-btn is-primary" onClick={signIn.open} disabled={signIn.busy}>Open browser</button>
            <button type="button" className="teams-btn" onClick={signIn.copy} disabled={signIn.busy}>{signIn.copied ? 'Link copied' : 'Copy link'}</button>
            <button type="button" className="teams-btn" onClick={signIn.cancel}>Cancel</button>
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

/**
 * Teams, in one place. The team is the page: its name is the heading and the
 * way to another team, and its people, Apps and settings are under it. Teams
 * waiting for you come first. `renderApps` draws this machine's App manager
 * where the host has one; the web door has none.
 */
export default function TeamsView({ directory, email, signedIn: inCloud, signInEnded = false, headingId, harnesses = null, renderApps = null, askShared = null, actShared = null, onOpenChat = null, synced = false, computer = null }) {
  const id = useId()
  const [form, setForm] = useState(null)
  // The team just made here opens on inviting.
  const [made, setMade] = useState(null)
  const { state, teams, invites, joinable, unverified, canCreate = true, request, reload, selected, selectTeam, news, sawShared } = directory
  const [tabs, setTabs] = useState({})
  const tab = selected ? tabs[selected.id] ?? firstTab(selected, made === selected.id) : null
  // Opening on inviting is a start, not a rule: it stays where it was when the first person joins.
  useEffect(() => {
    if (tab && !tabs[selected.id]) setTabs((old) => ({ ...old, [selected.id]: tab }))
  }, [tab, tabs, selected?.id])
  const shares = useTeamShares(request, inCloud && !signInEnded ? selected?.id : null, selected?.shared_at)
  // The list on screen is a list seen, whatever is new in it.
  useEffect(() => { if (tab === 'chats' && shares.rows) sawShared(selected) }, [tab, shares.rows, selected, sawShared])
  // The chat being read, as the list last had it: one that is not shared any more is still the one on screen.
  const [reading, setReading] = useState(null)
  const read = reading && reading.team === selected?.id ? shares.rows?.find((row) => row.id === reading.row.id) ?? reading.row : null
  const stopShare = async (row) => {
    await request('DELETE', `/${seg(selected.id)}/shares/${seg(row.id)}`)
    shares.refresh()
    sharedChatsChanged()
  }
  const joined = (teamId, kind) => {
    if (kind === 'create') setMade(teamId)
    if (teamId) selectTeam(teamId)
    setForm(null)
    reload()
  }
  const signedIn = inCloud && !signInEnded
  const ready = signedIn && state && !state.error
  const waiting = ready && invites.length + joinable.length > 0
  const shortWindow = useShortWindow()
  const heading = headingId ?? id + '-heading'

  if (!signedIn) {
    return (
      <div className="panel teams-panel"><div className="teams-content">
        <TeamsSignIn headingId={heading} ended={signInEnded} />
      </div></div>
    )
  }
  if (read && askShared) {
    return (
      <SharedChat key={read.id} team={selected} row={read} ask={askShared} act={actShared} computer={computer} synced={synced}
        onBack={() => setReading(null)} onStop={stopShare} onOpenChat={onOpenChat} />
    )
  }
  return (
    <div className="panel teams-panel">
      <div className="teams-content">
        {ready && selected
          ? <TeamSwitcher team={selected} name={selected.name} teams={teams} news={news} canCreate={canCreate} onSelect={selectTeam} onStart={setForm} headingId={heading} />
          : <h1 id={heading} className="teams-title" data-page-head="">Teams</h1>}

        {ready && selected && (
          <MotionFold open={Boolean(form)}>
            {form && <StartTeam key={form} kind={form} request={request} onDone={joined} onCancel={() => setForm(null)} asked />}
          </MotionFold>
        )}
        <MotionFold open={Boolean(ready && unverified)}>
          {ready && unverified && <VerifyEmail email={directory.email ?? email} request={request} onVerified={reload} />}
        </MotionFold>
        <MotionFold open={Boolean(waiting)}>
          {waiting && <Offers invites={invites} joinable={joinable} request={request} onJoined={joined} short={shortWindow && Boolean(selected)} />}
        </MotionFold>

        {!state ? (
          <LoadingIndicator skeleton label="Loading your teams" />
        ) : state.error ? (
          <div className="teams-problem" role="status">
            <p>{state.error}</p>
            <button type="button" className="teams-btn" onClick={reload}>Retry</button>
          </div>
        ) : !selected ? (
          <div className="teams-first">
            {canCreate ? <>
              <StartTeam key={form ?? 'create'} kind={form ?? 'create'} request={request} onDone={joined} asked={Boolean(form)} />
              <button type="button" className="teams-text-btn" onClick={() => setForm(form === 'join' ? 'create' : 'join')}>
                {form === 'join' ? 'Start a team instead' : 'Join with a code'}
              </button>
            </> : <>
              <p className="teams-hint">Teams is not included with this account. You can join a team you are invited to.</p>
              <StartTeam key="join" kind="join" request={request} onDone={joined} />
            </>}
          </div>
        ) : (
          <Team team={selected} fresh={made === selected.id} request={request} self={email} reload={reload}
            harnesses={harnesses} renderApps={renderApps} tab={tab} setTab={(next) => setTabs((old) => ({ ...old, [selected.id]: next }))}
            shares={shares} news={news.includes(selected.id)} onStop={stopShare} onOpen={(row) => setReading({ team: selected.id, row })} />
        )}
      </div>
    </div>
  )
}
