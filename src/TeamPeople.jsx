import MotionFold from './MotionFold.jsx'
import PickerMenu from './PickerMenu.jsx'
import { useDeferredValue, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from 'react'
import {
  ArrowDown, ArrowUp, CaretDown, Copy, DotsThree, EnvelopeSimple, Eye, LinkBreak, LinkSimple, MagnifyingGlass, SignOut, Trash, User, X,
} from '@phosphor-icons/react'
import { seg } from './shape.js'
import {
  DEFAULT_SORT, ROLE_DETAIL, SCAN_LIMIT, batchOutcome, batchParts, changeProblem, csvFileName, emailsInText, expiringSoon, filterRoster,
  inviteOutcome, inviteState, inviteStuck, joinedDate, mayRemove, mergeBatches, needsUpdate, nextSort, parseEmails, renewParts, roleChoices,
  roleLabel, rosterCounts, rosterCsv, rosterRows, sortRoster, teamRoles,
} from './cloud-teams.js'
import { useTeamAction } from './use-team.js'

const PAGE = 200
const FILTERS = [['all', 'Everyone'], ['invited', 'Invited'], ['owner', 'Owners'], ['admin', 'Admins'], ['member', 'Members'], ['viewer', 'Viewers']]
const COLUMNS = [['person', 'Person'], ['joined', 'Joined'], ['role', 'Role']]
// The newest invitations are the ones someone comes here to see.
const INVITED_SORT = { key: 'joined', dir: 'desc' }
const FILE_LIMIT = 1024 * 1024
const NO_COPY = 'This device would not copy.'
const roleItems = (roles) => roles.map((role) => ({ id: role, name: roleLabel(role), detail: ROLE_DETAIL[role] }))
const plural = (count, one, many) => `${count} ${count === 1 ? one : many}`
const asRole = (role) => (role === 'admin' || role === 'owner' ? `an ${role}` : `a ${role}`)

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

function CopyButton({ copy }) {
  const [said, setSaid] = useState('')
  useEffect(() => { setSaid('') }, [copy.text])
  return (
    <button type="button" className="teams-text-btn" onClick={() => {
      Promise.resolve(navigator.clipboard?.writeText(copy.text) ?? Promise.reject()).then(() => setSaid('Copied'), () => setSaid(NO_COPY))
    }}>
      {said || copy.label}
    </button>
  )
}

// One field that grows with what is pasted into it. The line under it always
// has its place, so what it says never moves the list.
function InviteForm({ roles, fresh, onSend, pending, outcome, onEdit }) {
  const id = useId()
  const [text, setText] = useState('')
  const [role, setRole] = useState('member')
  const [choosing, setChoosing] = useState(false)
  const [dropping, setDropping] = useState(false)
  const [fileNote, setFileNote] = useState('')
  const field = useRef(null)
  const picker = useRef(null)
  const roleButton = useRef(null)
  useEffect(() => { if (fresh) field.current?.focus() }, [fresh])
  useLayoutEffect(() => {
    const box = field.current
    if (!box) return
    box.style.height = 'auto'
    box.style.height = `${box.scrollHeight + box.offsetHeight - box.clientHeight}px`
  }, [text])
  const { emails, invalid } = parseEmails(text)
  const pick = roles.includes(role) ? role : 'member'
  const tooMany = emails.length > 200
  const write = (next) => {
    setText(next)
    onEdit()
  }
  const submit = async (event) => {
    event.preventDefault()
    if (!emails.length || tooMany || pending) return
    // What could not be read stays in the field, to fix and send again.
    if (await onSend(emails, pick)) setText(invalid.join('\n'))
    field.current?.focus()
  }
  // A spreadsheet export or a text file gives up its email addresses, added
  // to whatever is already in the field.
  const readFiles = async (files) => {
    const list = [...(files ?? [])]
    if (!list.length) return
    const found = []
    for (const file of list) {
      if (file.size > FILE_LIMIT) {
        setFileNote(`${file.name} is over 1 MB. Export a smaller file or paste the emails.`)
        return
      }
      found.push(...emailsInText(await file.text()))
    }
    setFileNote(found.length ? '' : 'No email addresses in that file.')
    if (found.length) write([text.trim(), ...found].filter(Boolean).join('\n'))
    field.current?.focus()
  }
  const wrong = invalid.length === 1 ? `“${invalid[0]}” is not an email` : `${invalid.length} are not emails`
  const said = tooMany ? 'Invite up to 200 people at a time.'
    : fileNote || (outcome?.text ?? '')
      || (emails.length > 1 || (emails.length && invalid.length) ? `${plural(emails.length, 'person', 'people')}${invalid.length ? `, ${wrong}` : ''}` : invalid.length && text.includes('@') ? wrong : '')
  return (
    <form className="teams-invite" onSubmit={submit}>
      <label className="teams-label" htmlFor={id}>Invite people</label>
      <div className="teams-line">
        <textarea ref={field} id={id} className="teams-field" rows={1} value={text} spellCheck={false} autoCapitalize="off" enterKeyHint="send"
          data-dropping={dropping || undefined} placeholder="ana@acme.dev, bo@acme.dev" aria-describedby={id + '-said'}
          onChange={(event) => { setFileNote(''); write(event.target.value) }}
          onKeyDown={(event) => {
            if (event.key === 'Enter' && !event.shiftKey && !event.nativeEvent.isComposing) submit(event)
          }}
          onDragOver={(event) => {
            if (![...event.dataTransfer.types].includes('Files')) return
            event.preventDefault()
            setDropping(true)
          }}
          onDragLeave={() => setDropping(false)}
          onDrop={(event) => {
            if (!event.dataTransfer.files?.length) return
            event.preventDefault()
            setDropping(false)
            readFiles(event.dataTransfer.files)
          }} />
        <button ref={roleButton} type="button" className="teams-btn teams-role-pick" aria-haspopup="listbox" aria-expanded={choosing} data-picker="invite-role"
          aria-label={`Invite as ${roleLabel(pick)}`} onClick={() => setChoosing((open) => !open)}>
          {roleLabel(pick)}<CaretDown size={12} weight="bold" aria-hidden="true" />
        </button>
        {choosing && (
          <PickerMenu label="Invite as" items={roleItems(roles)} selectedId={pick} hideSearch portal wide align="right" opener={roleButton.current}
            onClose={() => setChoosing(false)} onChoose={(next) => { setRole(next); setChoosing(false) }} />
        )}
        <button type="submit" className="teams-btn is-primary" disabled={pending || !emails.length || tooMany}>{pending ? 'Inviting...' : 'Invite'}</button>
      </div>
      <p className={outcome?.problem || tooMany || fileNote ? 'teams-hint is-problem' : 'teams-hint'} role="status">
        <span id={id + '-said'}>{said || 'Paste a list, or'}</span>
        {said ? outcome?.copy && !fileNote && <CopyButton copy={outcome.copy} />
          : <button type="button" className="teams-text-btn" onClick={() => picker.current?.click()}>choose a file</button>}
      </p>
      <input ref={picker} type="file" accept=".csv,.txt,.tsv,text/csv,text/plain" multiple hidden
        onChange={(event) => { readFiles(event.target.files); event.target.value = '' }} />
    </form>
  )
}

// One link for the whole team, off until someone who runs it makes one. It
// never makes an admin.
function TeamLink({ link, domain, pending, onSet, onOff }) {
  const [menu, setMenu] = useState(false)
  const [asking, setAsking] = useState(false)
  const opener = useRef(null)
  const other = link?.role === 'viewer' ? 'member' : 'viewer'
  const items = [
    { id: 'role', name: `Join as ${other}`, icon: other === 'viewer' ? Eye : User },
    { id: 'reset', name: 'Make a new link', icon: LinkSimple },
    { id: 'off', name: 'Turn off', icon: LinkBreak, tone: 'danger' },
  ]
  return (
    <div className="teams-link">
      {link === undefined ? null : !link ? (
        <p><button type="button" className="teams-text-btn" disabled={pending} onClick={() => onSet('member')}>Create a team link</button> <span>Anyone who has it can join.</span></p>
      ) : asking ? (
        <p>
          <span>The current link stops working.</span>
          <Confirm label="Make a new link" tone="plain" busy={pending} onConfirm={() => { setAsking(false); onSet(link.role, true) }} onCancel={() => setAsking(false)} />
        </p>
      ) : (
        <p>
          <CopyButton copy={{ label: 'Copy team link', text: link.url }} /> <span>Anyone who has it joins as {asRole(link.role)}.</span>
          <button ref={opener} type="button" className="teams-icon-btn" aria-haspopup="menu" aria-expanded={menu} data-picker="team-link"
            aria-label="Team link actions" disabled={pending} onClick={() => setMenu((open) => !open)}>
            <DotsThree size={18} weight="bold" aria-hidden="true" />
          </button>
          {menu && (
            <PickerMenu label="Team link" presentation="actions" items={items} hideSearch portal opener={opener.current}
              renderIcon={({ icon: Icon }) => <Icon size={16} aria-hidden="true" />}
              onClose={() => setMenu(false)} onChoose={(action) => {
                setMenu(false)
                if (action === 'role') onSet(other)
                else if (action === 'reset') setAsking(true)
                else onOff()
              }} />
          )}
        </p>
      )}
      {domain && <p><span>Anyone with a verified <span className="pv">{domain}</span> email can join without an invitation.</span></p>}
    </div>
  )
}

function Confirm({ label, busy, onConfirm, onCancel, tone = 'danger', note }) {
  // Cancel lands where the menu button was, so a double click cannot reach
  // the answer that changes something.
  return (
    <span className="teams-confirm">
      {note && <small className="teams-confirm-note">{note}</small>}
      <button type="button" className={tone === 'danger' ? 'teams-btn is-danger' : 'teams-btn'} disabled={busy} onClick={onConfirm}>{label}</button>
      <button type="button" className="teams-btn" onClick={onCancel}>Cancel</button>
    </span>
  )
}

function SortButton({ column, label, sort, onSort }) {
  const active = sort.key === column
  const order = column === 'person' ? (sort.dir === 'asc' ? 'A to Z' : 'Z to A')
    : column === 'role' ? (sort.dir === 'asc' ? 'owners first' : 'viewers first')
      : sort.dir === 'desc' ? 'newest first' : 'oldest first'
  return (
    <button type="button" className={`teams-sort is-${column}`} aria-pressed={active}
      aria-label={active ? `Sorted by ${label.toLowerCase()}, ${order}. Reverse` : `Sort by ${label.toLowerCase()}`}
      onClick={() => onSort(column)}>
      {label}
      {active && (sort.dir === 'asc' ? <ArrowUp size={12} weight="bold" aria-hidden="true" /> : <ArrowDown size={12} weight="bold" aria-hidden="true" />)}
    </button>
  )
}

export default function TeamPeople({ detail, path, request, self, refresh, reload, fresh = false }) {
  const myRole = detail.role
  const inviteAs = teamRoles(myRole)
  const manager = inviteAs.length > 0
  // A locked team can only lose people.
  const open = !detail.locked
  const rows = useMemo(() => rosterRows(detail), [detail])
  const counts = useMemo(() => rosterCounts(rows), [rows])
  const owners = counts.owner
  // A small team is read whole; a big one is searched, filtered and changed
  // many people at a time.
  const big = rows.length > SCAN_LIMIT
  const search = useRef(null)
  const anchor = useRef(null)
  // The button that opened a menu. A click does not focus a button in every
  // webview, so each menu is told where it belongs.
  const opener = useRef(null)
  const openMenu = (event, key) => {
    opener.current = event.currentTarget
    setMenu((open) => open === key ? null : key)
  }
  const [query, setQuery] = useState('')
  const deferredQuery = useDeferredValue(query)
  const [filter, setFilter] = useState('all')
  const [sorts, setSorts] = useState({ people: DEFAULT_SORT, invited: INVITED_SORT })
  const list = filter === 'invited' ? 'invited' : 'people'
  const sort = big ? sorts[list] : DEFAULT_SORT
  const [shown, setShown] = useState(PAGE)
  const [selection, setSelection] = useState(() => new Set())
  const [outcome, setOutcome] = useState(null)
  const [menu, setMenu] = useState(null)
  const [armed, setArmed] = useState(null)
  // The selection a bulk question was asked about.
  const [askedOn, setAskedOn] = useState(null)
  const { pending, notice, setNotice, run } = useTeamAction(path, { refresh, reload })
  const visible = useMemo(() => sortRoster(big ? filterRoster(rows, { query: deferredQuery, filter }) : rows, sort), [rows, big, deferredQuery, filter, sort])
  useEffect(() => { setShown(PAGE) }, [deferredQuery, filter])
  // People just invited to a big team are shown as soon as the list has them.
  const showInvited = useRef(false)
  // A filter that empties (the last invite revoked) falls back to everyone.
  useEffect(() => {
    if (showInvited.current && counts.invited) {
      showInvited.current = false
      setQuery('')
      setFilter('invited')
    } else if (filter !== 'all' && (filter === 'invited' ? counts.invited : counts[filter]) === 0) setFilter('all')
  }, [counts, filter])
  // "/" finds someone from anywhere on the page, as in most admin tools.
  useEffect(() => {
    const onKey = (event) => {
      if (event.key !== '/' || event.ctrlKey || event.metaKey || event.altKey || !search.current) return
      const at = document.activeElement
      if (at && at !== document.body && (at.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(at.tagName))) return
      if (at && at !== document.body && !search.current.closest('.teams-panel')?.contains(at)) return
      event.preventDefault()
      search.current.focus()
    }
    document.addEventListener('keydown', onKey)
    return () => document.removeEventListener('keydown', onKey)
  }, [])

  const you = (row) => row.kind === 'member' && row.email.toLowerCase() === self?.toLowerCase()
  const choicesFor = (row) => row.kind === 'member' && open ? roleChoices(myRole, row.role, owners) : []
  const removable = (row) => row.kind === 'invite' ? manager && inviteAs.includes(row.role) : mayRemove(self, myRole, row, owners)
  const invitable = (row) => open && row.kind === 'invite' && manager && inviteAs.includes(row.role) && row.mail !== 'queued' && (row.mail !== 'off' || row.expired)
  const selectable = (row) => manager && !you(row) && (choicesFor(row).length > 0 || removable(row))
  const byKey = useMemo(() => new Map(rows.map((row) => [row.key, row])), [rows])
  // People who left or were removed fall out of the selection.
  useEffect(() => {
    setSelection((current) => {
      const kept = new Set([...current].filter((key) => big && byKey.has(key)))
      return kept.size === current.size ? current : kept
    })
  }, [byKey, big])
  const chosen = [...selection].map((key) => byKey.get(key)).filter(Boolean)
  const chosenMembers = chosen.filter((row) => row.kind === 'member')
  const bulkRoles = chosenMembers.length
    ? chosenMembers.map(choicesFor).reduce((common, each) => common.filter((role) => each.includes(role)))
    : []
  const allInvitable = chosen.length > 0 && chosen.every(invitable)
  // A Cloud from before emails answers a second invitation with a new code.
  const byCode = chosen.some((row) => row.mail === undefined)
  // A bulk question holds only for the selection it was asked about: choosing
  // a row more or less puts it away, so it never reaches someone else.
  const bulkAsk = askedOn === selection ? armed : null
  const ask = (what) => { setArmed(what); setAskedOn(selection) }
  const pageRows = visible.slice(0, shown)
  const pickable = visible.filter(selectable)
  const allPicked = pickable.length > 0 && pickable.every((row) => selection.has(row.key))

  // Shift picks every row between the last one chosen and this one.
  const choose = (row, range) => {
    const from = range && anchor.current ? visible.findIndex((each) => each.key === anchor.current) : -1
    const to = visible.findIndex((each) => each.key === row.key)
    setSelection((current) => {
      const next = new Set(current)
      const on = !current.has(row.key)
      if (from >= 0 && to >= 0) {
        for (const each of visible.slice(Math.min(from, to), Math.max(from, to) + 1)) {
          if (!selectable(each)) continue
          if (on) next.add(each.key)
          else next.delete(each.key)
        }
      } else if (on) next.add(row.key)
      else next.delete(row.key)
      return next
    })
    anchor.current = row.key
  }

  // One address per request on an older Cloud, for a short list.
  const postInvites = async (emails, role) => {
    try {
      return await request('POST', path + '/invites', emails.length === 1 ? { email: emails[0], role } : { emails, role })
    } catch (error) {
      if (emails.length === 1 || needsUpdate(error) !== 'cloud' || emails.length > 24) throw error
      const invites = []
      const skipped = []
      for (const email of emails) {
        try {
          invites.push(await request('POST', path + '/invites', { email, role }))
        } catch (each) {
          if (each?.status === 409) skipped.push({ email, reason: 'already_member' })
          else throw each
        }
      }
      return { invites, skipped }
    }
  }

  const sendInvites = async (emails, role) => {
    setOutcome(null)
    let answer = null
    const ok = await run('invite', async () => {
      answer = await postInvites(emails, role)
    }, { at: 'invite', problem: (error) => {
      setOutcome({ text: changeProblem(error), problem: true })
      return changeProblem(error)
    } })
    if (ok) {
      const said = inviteOutcome(answer)
      setOutcome(said)
      showInvited.current = said.sent > 0 && big
    }
    return ok
  }

  // Invites the same people again, which emails them and gives 7 more days.
  const inviteAgain = (targets) => {
    setMenu(null)
    setArmed(null)
    run(targets.length === 1 ? targets[0].key : 'bulk', async () => {
      const invites = []
      const skipped = []
      try {
        for (const part of renewParts(targets)) {
          const answer = await postInvites(part.emails, part.role)
          invites.push(...(Array.isArray(answer?.invites) ? answer.invites : answer?.code ? [answer] : []))
          skipped.push(...(answer?.skipped ?? []))
        }
      } catch (error) {
        if (!invites.length) throw error
        return { invites, skipped, stopped: changeProblem(error) }
      }
      return { invites, skipped }
    }, {
      at: 'roster',
      done: (answer) => {
        setSelection(new Set())
        return inviteOutcome(answer, { verb: 'Invited again:' })
      },
    })
  }

  const copyText = async (text) => {
    try {
      await navigator.clipboard.writeText(text)
      return true
    } catch {
      return false
    }
  }

  const copyInvite = (row) => {
    let copied = false
    return run(row.key, async () => {
      const answer = await request('POST', path + '/invites/' + seg(row.id) + '/resend', { mail: false })
      copied = await copyText(answer.url)
      return answer
    }, {
      at: 'roster',
      // Some webviews copy only straight from a press, so the link waits for one.
      done: (answer) => copied ? `Copied the link for ${row.email}.`
        : { text: `The link for ${row.email} is ready.`, copy: { label: 'Copy link', text: answer.url } },
    })
  }

  const setLink = (role, reset = false) => run('link', () => request('PUT', path + '/link', reset ? { role, reset } : { role }), {
    at: 'roster', done: () => reset ? 'New team link ready. The old one no longer works.' : undefined,
  })
  const turnOffLink = () => run('link', () => request('DELETE', path + '/link'), { at: 'roster', done: () => 'The team link is off.' })

  const removeOne = (row) => run(row.key, () => row.kind === 'invite'
    ? request('DELETE', path + '/invites/' + seg(row.id))
    : request('DELETE', path + '/members/' + seg(row.account_id)), {
    at: 'roster',
    leaving: you(row),
    done: () => row.kind === 'invite' ? `Revoked the invitation for ${row.email}.` : you(row) ? undefined : `Removed ${row.email}.`,
  }).finally(() => setArmed(null))

  const setRole = (row, role) => {
    setMenu(null)
    if (role === row.role) return
    run(row.key, () => request('PATCH', path + '/members/' + seg(row.account_id), { role }), {
      at: 'roster',
      done: () => `${row.email} is now ${role === 'admin' || role === 'owner' ? 'an' : 'a'} ${role}.`,
    })
  }

  const bulk = (change) => {
    setMenu(null)
    const body = {
      account_ids: chosenMembers.map((row) => row.account_id),
      ...(change === 'remove'
        ? { invite_ids: chosen.filter((row) => row.kind === 'invite').map((row) => row.id), remove: true }
        : { role: change }),
    }
    run('bulk', async () => {
      const answers = []
      try {
        for (const part of batchParts(body)) answers.push(await request('PATCH', path + '/members', part))
        return mergeBatches(answers)
      } catch (error) {
        // Parts already sent stay changed; say so, and what stopped the rest.
        if (answers.length) return { ...mergeBatches(answers), stopped: changeProblem(error) }
        // An older Cloud removes one person per request.
        if (change !== 'remove' || needsUpdate(error) !== 'cloud') throw error
        const changed = []
        for (const row of chosen) {
          await (row.kind === 'invite'
            ? request('DELETE', path + '/invites/' + seg(row.id))
            : request('DELETE', path + '/members/' + seg(row.account_id)))
          changed.push(row.key)
        }
        return { changed, skipped: [] }
      }
    }, {
      at: 'roster',
      done: (answer) => {
        setSelection(new Set())
        return batchOutcome(answer, change === 'remove' ? 'Removed' : 'Changed')
      },
    }).finally(() => setArmed(null))
  }

  const rowAction = async (row, action) => {
    setMenu(null)
    if (action === 'again') inviteAgain([row])
    else if (action === 'link') copyInvite(row)
    else if (action === 'remove') setArmed(row.key)
    else if (action === 'copy') {
      const ok = await copyText(row.email)
      setNotice({ at: 'roster', text: ok ? `Copied ${row.email}.` : NO_COPY, problem: !ok })
    }
  }
  const actionsFor = (row) => [
    ...(invitable(row) ? [{ id: 'again', name: row.mail === undefined ? 'New code' : row.mail === 'sent' || row.expired ? 'Send again' : 'Send email', icon: EnvelopeSimple }] : []),
    ...(row.kind === 'invite' && row.mail !== undefined && removable(row) ? [{ id: 'link', name: 'Copy link', icon: LinkSimple }] : []),
    { id: 'copy', name: 'Copy email', icon: Copy },
    ...(removable(row) ? [{
      id: 'remove', tone: 'danger', icon: row.kind === 'member' && you(row) ? SignOut : Trash,
      name: row.kind === 'invite' ? 'Revoke invitation' : you(row) ? 'Leave team' : 'Remove from team',
    }] : []),
  ]

  const note = notice?.at === 'roster' && (
    <div className={notice.problem ? 'teams-notice is-problem' : 'teams-notice'} role="status">
      <span>{notice.text}</span>
      {notice.copy && <CopyButton copy={notice.copy} />}
      <button type="button" className="teams-icon-btn" aria-label="Dismiss" onClick={() => setNotice(null)}><X size={13} aria-hidden="true" /></button>
    </div>
  )

  return (
    <div className={['teams-people-tab', big && 'is-big', big && manager && 'is-manager'].filter(Boolean).join(' ')}>
      {manager && open && (
        <InviteForm roles={inviteAs} fresh={fresh} onSend={sendInvites} pending={pending === 'invite'} outcome={outcome} onEdit={() => setOutcome(null)} />
      )}
      {manager && open && <TeamLink link={detail.link} domain={detail.domain} pending={Boolean(pending)} onSet={setLink} onOff={turnOffLink} />}

      {/* On a big team the controls stay in reach at row 300: search, then the
          filters or the bulk actions while people are selected, which share
          one slot of one height, then the column heads. */}
      <div className="teams-pinned">
        {big && (
          <div className="teams-filterbar">
            <label className="teams-search">
              <MagnifyingGlass size={15} aria-hidden="true" />
              <input ref={search} type="search" value={query} placeholder="Search people"
                aria-label="Search people" aria-keyshortcuts="/" onChange={(event) => setQuery(event.target.value)}
                onKeyDown={(event) => { if (event.key === 'Escape' && query) { event.preventDefault(); setQuery('') } }} />
            </label>
            {selection.size > 0 ? (
              <div className="teams-bulk" role="group" aria-label="Change selected people">
                <span className="teams-bulk-count" aria-live="polite">{selection.size} selected</span>
                {bulkAsk === 'bulk' ? (
                  <Confirm label={`Remove ${selection.size}`} busy={Boolean(pending)} onConfirm={() => bulk('remove')} onCancel={() => setArmed(null)} />
                ) : bulkAsk === 'again' ? (
                  <Confirm label={byCode ? 'Make new codes' : `Email ${plural(chosen.length, 'person', 'people')}`} tone="plain" note={byCode ? 'The old codes stop working.' : null}
                    busy={Boolean(pending)} onConfirm={() => inviteAgain(chosen)} onCancel={() => setArmed(null)} />
                ) : (
                  <>
                    {bulkRoles.length > 0 && (
                      <span className="teams-menu-anchor">
                        <button type="button" className="teams-btn" aria-haspopup="listbox" data-picker="bulk-role" aria-expanded={menu === 'bulk'}
                          disabled={Boolean(pending)} onClick={(event) => openMenu(event, 'bulk')}>
                          Set role<CaretDown size={12} weight="bold" aria-hidden="true" />
                        </button>
                        {menu === 'bulk' && (
                          <PickerMenu label="New role" items={roleItems(bulkRoles)} hideSearch portal wide opener={opener.current} onClose={() => setMenu(null)} onChoose={bulk} />
                        )}
                      </span>
                    )}
                    {allInvitable && (
                      <button type="button" className="teams-btn" disabled={Boolean(pending)} onClick={() => ask('again')}>{byCode ? 'New codes' : 'Send again'}</button>
                    )}
                    {chosen.every(removable) && (
                      <button type="button" className="teams-btn" disabled={Boolean(pending)} onClick={() => ask('bulk')}>Remove</button>
                    )}
                    <button type="button" className="teams-text-btn" onClick={() => setSelection(new Set())}>Clear</button>
                  </>
                )}
              </div>
            ) : (
              <>
                <div className="teams-filters" role="group" aria-label="Show">
                  {FILTERS.filter(([key]) => key === 'all' || (key === 'invited' ? manager && counts.invited : counts[key]) > 0).map(([key, label]) => (
                    <button key={key} type="button" aria-pressed={filter === key} onClick={() => setFilter(key)}>
                      {label}<span>{key === 'all' ? counts.all : key === 'invited' ? counts.invited : counts[key]}</span>
                    </button>
                  ))}
                </div>
                {manager && <button type="button" className="teams-text-btn teams-export" title="Download everyone as a CSV file" onClick={() => exportRoster(detail)}>Export</button>}
              </>
            )}
          </div>
        )}
        {big && visible.length > 0 && (
          <div className="teams-colhead">
            {manager && (
              <input type="checkbox" className="teams-check" checked={allPicked} disabled={!pickable.length}
                ref={(node) => { if (node) node.indeterminate = selection.size > 0 && !allPicked }}
                aria-label={allPicked ? 'Clear selection' : `Select all ${pickable.length} matching`}
                title={allPicked ? 'Clear selection' : `Select all ${pickable.length} matching`}
                onChange={() => setSelection(allPicked ? new Set() : new Set(pickable.map((row) => row.key)))} />
            )}
            {COLUMNS.map(([column, label]) => (
              <SortButton key={column} column={column} label={column === 'joined' && list === 'invited' ? 'Invited' : label} sort={sort}
                onSort={(key) => setSorts((current) => ({ ...current, [list]: nextSort(current[list], key) }))} />
            ))}
          </div>
        )}
        {/* A note eases open, so the list below glides rather than jumps. */}
        <MotionFold open={Boolean(note)}>{note}</MotionFold>
      </div>

      {visible.length === 0 ? (
        <div className="teams-empty">
          <p>{query.trim() ? `No one matches “${query.trim()}”.` : 'No one here yet.'}</p>
          {query.trim() && <button type="button" className="teams-text-btn" onClick={() => setQuery('')}>Clear search</button>}
        </div>
      ) : (
        <ul className="teams-roster" aria-label={filter === 'invited' ? 'Invited people' : 'People on this team'}>
          {pageRows.map((row) => {
            const choices = choicesFor(row)
            const mine = you(row)
            const invite = row.kind === 'invite'
            const joined = joinedDate(row)
            const when = invite ? inviteState(row) : big || !joined ? joined : `Joined ${joined}`
            const stuck = invite && (inviteStuck(row) || expiringSoon(row))
            return (
              <li key={row.key} className={invite ? 'teams-row is-invite' : 'teams-row'} data-selected={selection.has(row.key) || undefined}>
                {big && manager && (
                  <input type="checkbox" className="teams-check" checked={selection.has(row.key)} disabled={!selectable(row)}
                    aria-label={`Select ${row.email}`} onChange={(event) => choose(row, event.nativeEvent?.shiftKey)} />
                )}
                <span className="teams-row-person"><span className="pv">{row.email}</span>{mine && <small>You</small>}</span>
                {armed === row.key ? (
                  <span className="teams-row-confirm">
                    <Confirm label={invite ? 'Revoke invitation' : mine ? 'Leave team' : 'Remove from team'} busy={Boolean(pending)}
                      onConfirm={() => removeOne(row)} onCancel={() => setArmed(null)} />
                  </span>
                ) : (
                  <>
                    <span className={stuck ? 'teams-row-when is-problem' : 'teams-row-when'}>{when}</span>
                    <span className="teams-row-role">
                      {!invite && choices.length > 0 && !mine ? (
                        <span className="teams-menu-anchor">
                          <button type="button" className="teams-role-btn" aria-haspopup="listbox" data-picker="role" aria-expanded={menu === row.key}
                            aria-label={`Role for ${row.email}: ${roleLabel(row.role)}`} disabled={Boolean(pending)}
                            onClick={(event) => openMenu(event, row.key)}>
                            {pending === row.key ? 'Saving...' : roleLabel(row.role)}<CaretDown size={11} weight="bold" aria-hidden="true" />
                          </button>
                          {menu === row.key && (
                            <PickerMenu label={`Role for ${row.email}`} items={roleItems(choices)} selectedId={row.role} hideSearch portal wide align="right"
                              opener={opener.current}
                              onClose={() => setMenu(null)} onChoose={(role) => setRole(row, role)} />
                          )}
                        </span>
                      ) : (
                        <span className="teams-role">{roleLabel(row.role)}</span>
                      )}
                    </span>
                    <span className="teams-row-menu teams-menu-anchor">
                      <button type="button" className="teams-icon-btn" aria-haspopup="menu" aria-expanded={menu === 'actions:' + row.key}
                        data-picker="person-actions" aria-label={`Actions for ${row.email}`} title="Actions" disabled={Boolean(pending)}
                        onClick={(event) => openMenu(event, 'actions:' + row.key)}>
                        <DotsThree size={18} weight="bold" aria-hidden="true" />
                      </button>
                      {menu === 'actions:' + row.key && (
                        <PickerMenu label={`Actions for ${row.email}`} presentation="actions" items={actionsFor(row)} hideSearch portal align="right"
                          opener={opener.current}
                          renderIcon={({ icon: Icon }) => <Icon size={16} aria-hidden="true" />}
                          onClose={() => setMenu(null)} onChoose={(action) => rowAction(row, action)} />
                      )}
                    </span>
                  </>
                )}
              </li>
            )
          })}
        </ul>
      )}
      {visible.length > shown && (
        <button type="button" className="teams-btn teams-more" onClick={() => setShown((n) => n + PAGE)}>
          Show {Math.min(PAGE, visible.length - shown)} more of {visible.length}
        </button>
      )}
      {manager && !big && rows.length > 1 && (
        <button type="button" className="teams-text-btn teams-export" title="Download everyone as a CSV file" onClick={() => exportRoster(detail)}>Export list</button>
      )}
    </div>
  )
}
