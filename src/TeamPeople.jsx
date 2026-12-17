import MotionFold from './MotionFold.jsx'
import PickerMenu from './PickerMenu.jsx'
import { useDeferredValue, useEffect, useId, useMemo, useRef, useState } from 'react'
import {
  ArrowClockwise, ArrowDown, ArrowUp, CaretDown, Check, Copy, DotsThree, FileArrowUp, MagnifyingGlass, SignOut, Trash, X,
} from '@phosphor-icons/react'
import { seg } from './shape.js'
import {
  DEFAULT_SORT, ROLE_DETAIL, batchOutcome, batchParts, changeProblem, emailsInText, expiringSoon, filterRoster, initials, inviteEnds,
  inviteOutcome, joinedDate, mayRemove, mergeBatches, needsUpdate, nextSort, parseEmails, renewParts, roleChoices, roleLabel, rosterCounts,
  rosterRows, sortRoster, teamHue, teamRoles,
} from './cloud-teams.js'
import { useTeamAction } from './use-team.js'

const PAGE = 200
const FILTERS = [['all', 'Everyone'], ['owner', 'Owners'], ['admin', 'Admins'], ['member', 'Members'], ['viewer', 'Viewers'], ['invited', 'Invited']]
const COLUMNS = [['person', 'Person'], ['role', 'Role'], ['joined', 'Joined']]
const FILE_LIMIT = 1024 * 1024
const roleItems = (roles) => roles.map((role) => ({ id: role, name: roleLabel(role), detail: ROLE_DETAIL[role] }))
const plural = (count, one, many) => `${count} ${count === 1 ? one : many}`

function invitesIn(answer) {
  return Array.isArray(answer?.invites) ? answer.invites : answer?.code ? [answer] : []
}

function InviteForm({ roles, domain, onSend, onClose, pending, outcome, onCopy, copied, focusKey }) {
  const id = useId()
  const [text, setText] = useState('')
  const [role, setRole] = useState('member')
  const [dropping, setDropping] = useState(false)
  const [fileNote, setFileNote] = useState('')
  const field = useRef(null)
  const picker = useRef(null)
  // The form opens only when someone asks for it, so taking focus is expected.
  useEffect(() => { field.current?.focus() }, [focusKey])
  const { emails, invalid } = parseEmails(text)
  const pick = roles.includes(role) ? role : 'member'
  const tooMany = emails.length > 200
  const submit = async (event) => {
    event.preventDefault()
    if (!emails.length || tooMany || pending) return
    // What could not be read stays in the box, to fix and send again.
    if (await onSend(emails, pick)) setText(invalid.join('\n'))
  }
  // A spreadsheet export or a text file gives up its email addresses, added
  // to whatever is already in the box.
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
    if (found.length) setText((current) => [current.trim(), ...found].filter(Boolean).join('\n'))
    field.current?.focus()
  }
  const count = tooMany ? 'Invite up to 200 people at a time.'
    : fileNote || (emails.length ? `${plural(emails.length, 'person', 'people')}${invalid.length ? `, ${invalid.length} not an email` : ''}`
      : invalid.length ? `${invalid.length} not an email` : ' ')
  return (
    <form className="teams-invite" onSubmit={submit} aria-labelledby={id + '-title'}>
      <div className="teams-invite-head">
        <h3 id={id + '-title'}>Invite people</h3>
        <button type="button" className="teams-icon-btn" aria-label="Close" title="Close" onClick={onClose}><X size={15} aria-hidden="true" /></button>
      </div>
      <p>
        Paste emails from anywhere, or drop a CSV file. People see the invite in RMA when they sign in with that email.
        {domain && <> Anyone with a verified <span className="pv">{domain}</span> email can already join without one.</>}
      </p>
      <label htmlFor={id + '-emails'} className="teams-visually-hidden">Emails</label>
      <textarea ref={field} id={id + '-emails'} className="teams-field teams-emails" rows={4} value={text} spellCheck={false}
        data-dropping={dropping || undefined} placeholder={'ana@company.com\nbo@company.com'} aria-describedby={id + '-count'}
        onChange={(event) => setText(event.target.value)}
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
      <div className="teams-invite-row">
        <fieldset className="teams-seg">
          <legend>Join as</legend>
          <div>
            {roles.map((option) => (
              <label key={option} title={ROLE_DETAIL[option]}>
                <input type="radio" name={id + '-role'} checked={option === pick} onChange={() => setRole(option)} />
                <span>{roleLabel(option)}</span>
              </label>
            ))}
          </div>
        </fieldset>
        <p id={id + '-count'} className={invalid.length || tooMany || fileNote ? 'teams-invite-count is-problem' : 'teams-invite-count'} aria-live="polite">
          {count}
        </p>
        <input ref={picker} type="file" accept=".csv,.txt,.tsv,text/csv,text/plain" multiple hidden
          onChange={(event) => { readFiles(event.target.files); event.target.value = '' }} />
        <button type="button" className="teams-btn is-quiet" onClick={() => picker.current?.click()}>
          <FileArrowUp size={15} aria-hidden="true" />From a file
        </button>
        <button type="submit" className="teams-btn is-primary" disabled={pending || !emails.length || tooMany}>
          {pending ? 'Inviting...' : emails.length > 1 ? `Invite ${emails.length} people` : 'Invite'}
        </button>
      </div>
      <div className="teams-note-slot">
        <MotionFold open={Boolean(outcome)}>
          {outcome && (
            <div className={outcome.problem ? 'teams-notice is-problem' : 'teams-notice'} role="status">
              <p>{outcome.text}</p>
              {outcome.codes && (
                <button type="button" className="teams-btn is-quiet" onClick={() => onCopy(outcome.codes)}>
                  {copied ? <><Check size={14} weight="bold" aria-hidden="true" />Copied</> : <><Copy size={14} aria-hidden="true" />Copy invite codes</>}
                </button>
              )}
            </div>
          )}
        </MotionFold>
      </div>
    </form>
  )
}

function Confirm({ label, busy, onConfirm, onCancel, tone = 'danger', note }) {
  // Cancel lands where the menu button was, so a double click cannot reach
  // the answer that changes something.
  return (
    <span className="teams-confirm">
      {note && <small className="teams-confirm-note">{note}</small>}
      <button type="button" className={tone === 'danger' ? 'teams-btn is-danger' : 'teams-btn'} disabled={busy} onClick={onConfirm}>{label}</button>
      <button type="button" className="teams-btn is-quiet" onClick={onCancel}>Cancel</button>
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

export default function TeamPeople({ detail, path, request, self, refresh, reload, inviting = false, onInviting, inviteFocus = 0 }) {
  const myRole = detail.role
  const inviteAs = teamRoles(myRole)
  const manager = inviteAs.length > 0
  const rows = useMemo(() => rosterRows(detail), [detail])
  const counts = useMemo(() => rosterCounts(rows), [rows])
  const owners = counts.owner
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
  const [sort, setSort] = useState(DEFAULT_SORT)
  const [shown, setShown] = useState(PAGE)
  const [selection, setSelection] = useState(() => new Set())
  const [outcome, setOutcome] = useState(null)
  const [copied, setCopied] = useState('')
  const [menu, setMenu] = useState(null)
  const [armed, setArmed] = useState(null)
  // The selection a bulk question was asked about.
  const [askedOn, setAskedOn] = useState(null)
  const { pending, notice, setNotice, run } = useTeamAction(path, { refresh, reload })
  const [team, setTeam] = useState(path)
  if (team !== path) {
    setTeam(path)
    setQuery('')
    setFilter('all')
    setShown(PAGE)
    setSelection(new Set())
    setOutcome(null)
    setMenu(null)
    setArmed(null)
  }
  // An invite form opened again starts without the last answer.
  const [wasInviting, setWasInviting] = useState(inviting)
  if (wasInviting !== inviting) {
    setWasInviting(inviting)
    if (inviting) setOutcome(null)
  }
  const visible = useMemo(() => sortRoster(filterRoster(rows, { query: deferredQuery, filter }), sort), [rows, deferredQuery, filter, sort])
  useEffect(() => { setShown(PAGE) }, [deferredQuery, filter])
  // A filter that empties (the last invite revoked) falls back to everyone.
  useEffect(() => {
    if (filter !== 'all' && (filter === 'invited' ? counts.invited : counts[filter]) === 0) setFilter('all')
  }, [counts, filter])
  // "/" finds someone from anywhere on the page, as in most admin tools.
  useEffect(() => {
    const onKey = (event) => {
      if (event.key !== '/' || event.ctrlKey || event.metaKey || event.altKey) return
      const at = document.activeElement
      if (at && at !== document.body && (at.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(at.tagName))) return
      if (at && at !== document.body && !search.current?.closest('.teams-panel')?.contains(at)) return
      event.preventDefault()
      search.current?.focus()
    }
    document.addEventListener('keydown', onKey)
    return () => document.removeEventListener('keydown', onKey)
  }, [])

  const you = (row) => row.kind === 'member' && row.email.toLowerCase() === self?.toLowerCase()
  const choicesFor = (row) => row.kind === 'member' ? roleChoices(myRole, row.role, owners) : []
  const removable = (row) => row.kind === 'invite' ? manager && inviteAs.includes(row.role) : mayRemove(self, myRole, row, owners)
  const renewable = (row) => row.kind === 'invite' && manager && inviteAs.includes(row.role)
  const selectable = (row) => manager && !you(row) && (choicesFor(row).length > 0 || removable(row))
  const byKey = useMemo(() => new Map(rows.map((row) => [row.key, row])), [rows])
  // People who left or were removed fall out of the selection.
  useEffect(() => {
    setSelection((current) => {
      const kept = new Set([...current].filter((key) => byKey.has(key)))
      return kept.size === current.size ? current : kept
    })
  }, [byKey])
  const chosen = [...selection].map((key) => byKey.get(key)).filter(Boolean)
  const chosenMembers = chosen.filter((row) => row.kind === 'member')
  const bulkRoles = chosenMembers.length
    ? chosenMembers.map(choicesFor).reduce((common, list) => common.filter((role) => list.includes(role)))
    : []
  const allRenewable = chosen.length > 0 && chosen.every(renewable)
  // A bulk question holds only for the selection it was asked about: choosing
  // a row more or less puts it away, so Renew never reaches a member.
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
    let answer = null
    const ok = await run('invite', async () => {
      answer = await postInvites(emails, role)
    }, { at: 'invite', problem: (error) => {
      setOutcome({ text: changeProblem(error), problem: true })
      return changeProblem(error)
    } })
    if (ok) {
      setCopied('')
      setOutcome(inviteOutcome(answer))
    }
    return ok
  }

  const copy = async (text, where) => {
    try {
      await navigator.clipboard.writeText(text)
      setCopied(where)
      return true
    } catch {
      return false
    }
  }

  const copyCodes = async (codes) => {
    if (!await copy(codes, 'invite')) {
      setOutcome((current) => current && { ...current, text: current.text + ' This device would not copy. Try again from the desktop app.' })
    }
  }

  // A new code replaces the one sent before, for 7 more days.
  const renew = (targets) => {
    setMenu(null)
    run(targets.length === 1 ? targets[0].key : 'bulk', async () => {
      const invites = []
      const skipped = []
      try {
        for (const part of renewParts(targets)) {
          const answer = await postInvites(part.emails, part.role)
          invites.push(...invitesIn(answer))
          skipped.push(...(answer?.skipped ?? []))
        }
      } catch (error) {
        if (!invites.length) throw error
        return { invites, skipped, stopped: changeProblem(error) }
      }
      return { invites, skipped }
    }, {
      at: 'roster',
      done: ({ invites, skipped, stopped }) => {
        setSelection(new Set())
        setCopied('')
        const count = invites.length
        const parts = [count
          ? `Renewed ${plural(count, 'invite', 'invites')} for 7 days. The ${count === 1 ? 'old code no longer works' : 'old codes no longer work'}.`
          : 'Nothing was renewed.']
        if (skipped.length) parts.push(`${skipped.length} could not be renewed.`)
        if (stopped) parts.push(`The rest were not renewed: ${stopped}`)
        return { text: parts.join(' '), codes: invites.filter((row) => row.code).map((row) => `${row.email}\t${row.code}`).join('\n') }
      },
    })
  }

  const removeOne = (row) => run(row.key, () => row.kind === 'invite'
    ? request('DELETE', path + '/invites/' + seg(row.id))
    : request('DELETE', path + '/members/' + seg(row.account_id)), {
    at: 'roster',
    leaving: you(row),
    done: () => row.kind === 'invite' ? `Revoked the invite for ${row.email}.` : you(row) ? undefined : `Removed ${row.email}.`,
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
    if (action === 'renew') setArmed('renew:' + row.key)
    else if (action === 'remove') setArmed(row.key)
    else if (action === 'copy') {
      const ok = await copy(row.email, row.key)
      setNotice({ at: 'roster', text: ok ? `Copied ${row.email}.` : 'This device would not copy. Try again from the desktop app.', problem: !ok })
    }
  }
  const actionsFor = (row) => [
    ...(renewable(row) ? [{ id: 'renew', name: 'Renew invite', note: 'Sends a new code that lasts 7 days. The old code stops working.', icon: ArrowClockwise }] : []),
    { id: 'copy', name: 'Copy email', icon: Copy },
    ...(removable(row) ? [{
      id: 'remove', tone: 'danger', icon: row.kind === 'member' && you(row) ? SignOut : Trash,
      name: row.kind === 'invite' ? 'Revoke invite' : you(row) ? 'Leave team' : 'Remove from team',
    }] : []),
  ]

  const note = notice?.at === 'roster' && (
    <div className={notice.problem ? 'teams-notice is-problem' : 'teams-notice'} role="status">
      <span>{notice.text}</span>
      <span className="teams-notice-actions">
        {notice.codes && (
          <button type="button" className="teams-btn is-quiet" onClick={() => copy(notice.codes, 'roster-codes')}>
            {copied === 'roster-codes' ? <><Check size={14} weight="bold" aria-hidden="true" />Copied</> : <><Copy size={14} aria-hidden="true" />Copy new codes</>}
          </button>
        )}
        <button type="button" className="teams-notice-close" aria-label="Dismiss" onClick={() => setNotice(null)}><X size={13} aria-hidden="true" /></button>
      </span>
    </div>
  )

  return (
    <div className={manager ? 'teams-people-tab is-manager' : 'teams-people-tab'}>
      {manager && (
        <MotionFold open={inviting}>
          <InviteForm roles={inviteAs} domain={detail.domain} onSend={sendInvites} onClose={() => onInviting?.(false)} pending={pending === 'invite'}
            outcome={outcome} onCopy={copyCodes} copied={copied === 'invite'} focusKey={inviteFocus} />
        </MotionFold>
      )}

      {/* The controls stay in reach at row 300: search, the filters or the
          bulk actions while people are selected, which share one slot of one
          height, then the column heads and any answer to what was just done. */}
      <div className="teams-pinned">
        <div className="teams-filterbar">
          <label className="teams-search">
            <MagnifyingGlass size={15} aria-hidden="true" />
            <input ref={search} type="search" value={query} placeholder="Search people"
              aria-label="Search people" aria-keyshortcuts="/" onChange={(event) => setQuery(event.target.value)}
              onKeyDown={(event) => { if (event.key === 'Escape' && query) { event.preventDefault(); setQuery('') } }} />
            {!query && <kbd className="teams-kbd" aria-hidden="true">/</kbd>}
          </label>
          {selection.size > 0 ? (
            <div className="teams-bulk" role="group" aria-label="Change selected people">
              <span className="teams-bulk-count" aria-live="polite">{selection.size} selected</span>
              {bulkAsk === 'bulk' ? (
                <Confirm label={`Remove ${selection.size}`} busy={Boolean(pending)} onConfirm={() => bulk('remove')} onCancel={() => setArmed(null)} />
              ) : bulkAsk === 'renew' ? (
                // A renewed invite gets a new code; any code already sent by hand stops working.
                <Confirm label={`Renew ${chosen.length}`} tone="plain" note={chosen.length === 1 ? 'The old code stops working.' : 'The old codes stop working.'}
                  busy={Boolean(pending)} onConfirm={() => { setArmed(null); renew(chosen) }} onCancel={() => setArmed(null)} />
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
                  {allRenewable && (
                    <button type="button" className="teams-btn" disabled={Boolean(pending)} onClick={() => ask('renew')}>
                      <ArrowClockwise size={14} aria-hidden="true" />Renew<span className="teams-btn-more"> {chosen.length === 1 ? 'invite' : `${chosen.length} invites`}</span>
                    </button>
                  )}
                  {chosen.every(removable) && (
                    <button type="button" className="teams-btn" disabled={Boolean(pending)} onClick={() => ask('bulk')}>Remove</button>
                  )}
                  <button type="button" className="teams-btn is-quiet teams-bulk-clear" aria-label="Clear selection" onClick={() => setSelection(new Set())}>
                    <X size={14} aria-hidden="true" /><span className="teams-btn-label">Clear</span>
                  </button>
                </>
              )}
            </div>
          ) : (
            <div className="teams-filters" role="group" aria-label="Show">
              {FILTERS.filter(([key]) => key === 'all' || (key === 'invited' ? manager && counts.invited : counts[key]) > 0).map(([key, label]) => (
                <button key={key} type="button" aria-pressed={filter === key} onClick={() => setFilter(key)}>
                  {label}<span>{key === 'all' ? counts.all : key === 'invited' ? counts.invited : counts[key]}</span>
                </button>
              ))}
            </div>
          )}
        </div>
        {visible.length > 0 && (
          <div className="teams-colhead">
            {manager && (
              <input type="checkbox" className="teams-check" checked={allPicked} disabled={!pickable.length}
                ref={(node) => { if (node) node.indeterminate = selection.size > 0 && !allPicked }}
                aria-label={allPicked ? 'Clear selection' : `Select all ${pickable.length} matching`}
                title={allPicked ? 'Clear selection' : `Select all ${pickable.length} matching`}
                onChange={() => setSelection(allPicked ? new Set() : new Set(pickable.map((row) => row.key)))} />
            )}
            {COLUMNS.map(([column, label]) => (
              <SortButton key={column} column={column} label={label} sort={sort} onSort={(key) => setSort((current) => nextSort(current, key))} />
            ))}
          </div>
        )}
        {/* A note eases open, so the list below glides rather than jumps. */}
        <MotionFold open={Boolean(note)}>{note}</MotionFold>
      </div>

      {visible.length === 0 ? (
        <div className="teams-empty">
          <p>{query.trim() ? `No one matches “${query.trim()}”.` : 'No one here yet.'}</p>
          {query.trim() && <button type="button" className="teams-btn is-quiet" onClick={() => setQuery('')}>Clear search</button>}
        </div>
      ) : (
        <ul className="teams-roster" aria-label={filter === 'invited' ? 'Invited people' : 'People on this team'}>
          {pageRows.map((row) => {
            const choices = choicesFor(row)
            const mine = you(row)
            const invite = row.kind === 'invite'
            const when = invite ? inviteEnds(row) : joinedDate(row)
            const soon = invite && expiringSoon(row)
            const actions = actionsFor(row)
            return (
              <li key={row.key} className={invite ? 'teams-row is-invite' : 'teams-row'} data-selected={selection.has(row.key) || undefined}>
                {manager && (
                  <input type="checkbox" className="teams-check" checked={selection.has(row.key)} disabled={!selectable(row)}
                    aria-label={`Select ${row.email}`} onChange={(event) => choose(row, event.nativeEvent?.shiftKey)} />
                )}
                <span className={invite ? 'teams-avatar is-waiting' : 'teams-avatar'} style={invite ? undefined : { '--tm-person': teamHue(row.email) }}
                  aria-hidden="true">{initials(row.email)}</span>
                <div className="teams-row-person">
                  <span className="teams-row-email">
                    <span className="pv">{row.email}</span>
                    {mine && <span className="teams-pill is-you">You</span>}
                    {invite && <span className="teams-pill">Invited</span>}
                  </span>
                  <small className={soon ? 'teams-row-when is-soon' : 'teams-row-when'}>{when}</small>
                </div>
                {armed === row.key ? (
                  <span className="teams-row-confirm">
                    <Confirm label={invite ? 'Revoke invite' : mine ? 'Leave team' : 'Remove from team'} busy={Boolean(pending)}
                      onConfirm={() => removeOne(row)} onCancel={() => setArmed(null)} />
                  </span>
                ) : armed === 'renew:' + row.key ? (
                  <span className="teams-row-confirm">
                    <Confirm label="Renew" tone="plain" note="The old code stops working." busy={Boolean(pending)}
                      onConfirm={() => { setArmed(null); renew([row]) }} onCancel={() => setArmed(null)} />
                  </span>
                ) : (
                  <>
                    <div className="teams-row-role">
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
                        <span className="teams-role">{pending === row.key ? 'Saving...' : roleLabel(row.role)}</span>
                      )}
                    </div>
                    <div className={soon ? 'teams-row-date is-soon' : 'teams-row-date'}>{when}</div>
                    <div className="teams-row-menu">
                      <span className="teams-menu-anchor">
                        <button type="button" className="teams-icon-btn" aria-haspopup="menu" aria-expanded={menu === 'actions:' + row.key}
                          data-picker="person-actions" aria-label={`Actions for ${row.email}`} title="Actions" disabled={Boolean(pending)}
                          onClick={(event) => openMenu(event, 'actions:' + row.key)}>
                          <DotsThree size={18} weight="bold" aria-hidden="true" />
                        </button>
                        {menu === 'actions:' + row.key && (
                          <PickerMenu label={`Actions for ${row.email}`} presentation="actions" items={actions} hideSearch portal align="right"
                            opener={opener.current}
                            renderIcon={({ icon: Icon }) => <Icon size={16} aria-hidden="true" />}
                            onClose={() => setMenu(null)} onChoose={(action) => rowAction(row, action)} />
                        )}
                      </span>
                    </div>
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
    </div>
  )
}
