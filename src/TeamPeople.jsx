import MotionFold from './MotionFold.jsx'
import PickerMenu from './PickerMenu.jsx'
import { useDeferredValue, useEffect, useId, useMemo, useRef, useState } from 'react'
import { CaretDown, Check, Copy, MagnifyingGlass, UserPlus, X } from '@phosphor-icons/react'
import { seg } from './shape.js'
import {
  batchOutcome, batchParts, changeProblem, filterRoster, initials, inviteOutcome, mayRemove, mergeBatches, needsUpdate,
  parseEmails, roleChoices, roleLabel, rosterCounts, rosterRows, rowWhen, teamRoles,
} from './cloud-teams.js'
import { useTeamAction } from './use-team.js'

const PAGE = 200
const FILTERS = [['all', 'Everyone'], ['owner', 'Owners'], ['admin', 'Admins'], ['member', 'Members'], ['viewer', 'Viewers'], ['invited', 'Invited']]
const roleItems = (roles) => roles.map((role) => ({ id: role, name: roleLabel(role) }))

function InviteForm({ roles, domain, onSend, pending, outcome, onCopy, copied }) {
  const id = useId()
  const [text, setText] = useState('')
  const [role, setRole] = useState('member')
  const field = useRef(null)
  useEffect(() => { field.current?.focus() }, [])
  const { emails, invalid } = parseEmails(text)
  const pick = roles.includes(role) ? role : 'member'
  const tooMany = emails.length > 200
  const submit = async (event) => {
    event.preventDefault()
    if (!emails.length || tooMany || pending) return
    // What could not be read stays in the box, to fix and send again.
    if (await onSend(emails, pick)) setText(invalid.join('\n'))
  }
  return (
    <form className="teams-invite" onSubmit={submit} aria-labelledby={id + '-title'}>
      <h3 id={id + '-title'}>Invite people</h3>
      <p>
        Paste emails from anywhere, one per line or separated by commas. People see the invite in RMA when they sign in with that email.
        {domain && <> Anyone with a verified <span className="pv">{domain}</span> email can already join without one.</>}
      </p>
      <label htmlFor={id + '-emails'} className="teams-visually-hidden">Emails</label>
      <textarea ref={field} id={id + '-emails'} className="teams-field teams-emails" rows={4} value={text} spellCheck={false}
        placeholder={'ana@company.com\nbo@company.com'} aria-describedby={id + '-count'} onChange={(event) => setText(event.target.value)} />
      <div className="teams-invite-row">
        <fieldset className="teams-seg">
          <legend>Join as</legend>
          <div>
            {roles.map((option) => (
              <label key={option}>
                <input type="radio" name={id + '-role'} checked={option === pick} onChange={() => setRole(option)} />
                <span>{roleLabel(option)}</span>
              </label>
            ))}
          </div>
        </fieldset>
        <p id={id + '-count'} className={invalid.length || tooMany ? 'teams-invite-count is-problem' : 'teams-invite-count'} aria-live="polite">
          {tooMany ? 'Invite up to 200 people at a time.'
            : emails.length ? `${emails.length} ${emails.length === 1 ? 'person' : 'people'}${invalid.length ? `, ${invalid.length} not an email` : ''}`
              : invalid.length ? `${invalid.length} not an email` : ' '}
        </p>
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

function Confirm({ label, busy, onConfirm, onCancel }) {
  // Cancel takes the place of the first button, so a double click cannot
  // land on the destructive answer.
  return (
    <span className="teams-confirm">
      <button type="button" className="teams-btn is-danger" disabled={busy} onClick={onConfirm}>{label}</button>
      <button type="button" className="teams-btn is-quiet" onClick={onCancel}>Cancel</button>
    </span>
  )
}

export default function TeamPeople({ detail, path, request, self, refresh, reload }) {
  const id = useId()
  const myRole = detail.role
  const inviteAs = teamRoles(myRole)
  const manager = inviteAs.length > 0
  const rows = useMemo(() => rosterRows(detail), [detail])
  const counts = useMemo(() => rosterCounts(rows), [rows])
  const owners = counts.owner
  const [query, setQuery] = useState('')
  const deferredQuery = useDeferredValue(query)
  const [filter, setFilter] = useState('all')
  const [shown, setShown] = useState(PAGE)
  const [selection, setSelection] = useState(() => new Set())
  const [inviting, setInviting] = useState(false)
  const [outcome, setOutcome] = useState(null)
  const [copied, setCopied] = useState(false)
  const [menu, setMenu] = useState(null)
  const [armed, setArmed] = useState(null)
  const { pending, notice, setNotice, run } = useTeamAction(path, { refresh, reload })
  const [team, setTeam] = useState(path)
  if (team !== path) {
    setTeam(path)
    setQuery('')
    setFilter('all')
    setShown(PAGE)
    setSelection(new Set())
    setInviting(false)
    setOutcome(null)
    setMenu(null)
    setArmed(null)
  }
  const visible = useMemo(() => filterRoster(rows, { query: deferredQuery, filter }), [rows, deferredQuery, filter])
  useEffect(() => { setShown(PAGE) }, [deferredQuery, filter])
  // A filter that empties (the last invite revoked) falls back to everyone.
  useEffect(() => {
    if (filter !== 'all' && (filter === 'invited' ? counts.invited : counts[filter]) === 0) setFilter('all')
  }, [counts, filter])

  const you = (row) => row.kind === 'member' && row.email.toLowerCase() === self?.toLowerCase()
  const choicesFor = (row) => row.kind === 'member' ? roleChoices(myRole, row.role, owners) : []
  const removable = (row) => row.kind === 'invite' ? manager && inviteAs.includes(row.role) : mayRemove(self, myRole, row, owners)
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
  const pageRows = visible.slice(0, shown)
  const pickable = visible.filter(selectable)
  const allPicked = pickable.length > 0 && pickable.every((row) => selection.has(row.key))

  const toggle = (key) => setSelection((current) => {
    const next = new Set(current)
    if (next.has(key)) next.delete(key)
    else next.add(key)
    return next
  })

  const sendInvites = async (emails, role) => {
    let answer = null
    const ok = await run('invite', async () => {
      try {
        answer = await request('POST', path + '/invites', emails.length === 1 ? { email: emails[0], role } : { emails, role })
      } catch (error) {
        // An older Cloud takes one address per request.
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
        answer = { invites, skipped }
      }
    }, { at: 'invite', problem: (error) => {
      setOutcome({ text: changeProblem(error), problem: true })
      return changeProblem(error)
    } })
    if (ok) {
      setCopied(false)
      setOutcome(inviteOutcome(answer))
    }
    return ok
  }

  const copyCodes = async (codes) => {
    try {
      await navigator.clipboard.writeText(codes)
      setCopied(true)
    } catch {
      setOutcome((current) => current && { ...current, text: current.text + ' This device would not copy. Try again from the desktop app.' })
    }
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

  const note = notice?.at === 'roster' && (
    <p className={notice.problem ? 'teams-notice is-problem' : 'teams-notice'} role="status">
      <span>{notice.text}</span>
      <button type="button" className="teams-notice-close" aria-label="Dismiss" onClick={() => setNotice(null)}><X size={13} aria-hidden="true" /></button>
    </p>
  )

  return (
    <div className="teams-people-tab">
      <div className="teams-toolbar">
        <label className="teams-search">
          <MagnifyingGlass size={15} aria-hidden="true" />
          <input type="search" value={query} placeholder={`Search ${counts.all} ${counts.all === 1 ? 'person' : 'people'}`}
            aria-label="Search people" onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => { if (event.key === 'Escape' && query) { event.preventDefault(); setQuery('') } }} />
        </label>
        {manager && (
          <button type="button" className="teams-btn is-primary" aria-expanded={inviting} onClick={() => {
            setInviting((open) => !open)
            setOutcome(null)
          }}>
            <UserPlus size={15} aria-hidden="true" />Invite people
          </button>
        )}
      </div>

      {manager && (
        <MotionFold open={inviting}>
          <InviteForm roles={inviteAs} domain={detail.domain} onSend={sendInvites} pending={pending === 'invite'}
            outcome={outcome} onCopy={copyCodes} copied={copied} />
        </MotionFold>
      )}

      {/* One slot holds the filters, or the bulk actions while people are
          selected, so choosing someone never moves the list. */}
      <div className="teams-filterbar">
        {manager && (
          <input type="checkbox" className="teams-check" checked={allPicked} disabled={!pickable.length}
            ref={(node) => { if (node) node.indeterminate = selection.size > 0 && !allPicked }}
            aria-label={allPicked ? 'Clear selection' : `Select all ${pickable.length} shown`}
            onChange={() => setSelection(allPicked ? new Set() : new Set(pickable.map((row) => row.key)))} />
        )}
        {selection.size > 0 ? (
          <div className="teams-bulk" role="group" aria-label="Change selected people">
            <span className="teams-bulk-count" aria-live="polite">{selection.size} selected</span>
            {armed === 'bulk' ? (
              <Confirm label={`Remove ${selection.size}`} busy={Boolean(pending)} onConfirm={() => bulk('remove')} onCancel={() => setArmed(null)} />
            ) : (
              <>
                {bulkRoles.length > 0 && (
                  <span className="teams-menu-anchor">
                    <button type="button" className="teams-btn" aria-haspopup="listbox" data-picker="bulk-role" aria-expanded={menu === 'bulk'}
                      disabled={Boolean(pending)} onClick={() => setMenu((open) => open === 'bulk' ? null : 'bulk')}>
                      Change role<CaretDown size={12} weight="bold" aria-hidden="true" />
                    </button>
                    {menu === 'bulk' && (
                      <PickerMenu label="New role" items={roleItems(bulkRoles)} hideSearch portal onClose={() => setMenu(null)} onChoose={bulk} />
                    )}
                  </span>
                )}
                {chosen.every(removable) && (
                  <button type="button" className="teams-btn" disabled={Boolean(pending)} onClick={() => setArmed('bulk')}>Remove</button>
                )}
                <button type="button" className="teams-btn is-quiet" onClick={() => setSelection(new Set())}>Clear</button>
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

      {/* A note eases open, so the list below glides rather than jumps. */}
      <MotionFold open={Boolean(note)}>{note}</MotionFold>

      {visible.length === 0 ? (
        <p className="teams-empty">{query.trim() ? `No one matches “${query.trim()}”.` : 'No one here yet.'}</p>
      ) : (
        <ul className="teams-roster" aria-label={filter === 'invited' ? 'Invited people' : 'People on this team'}>
          {pageRows.map((row) => {
            const choices = choicesFor(row)
            const mine = you(row)
            const canPick = selectable(row)
            return (
              <li key={row.key} className={row.kind === 'invite' ? 'teams-row is-invite' : 'teams-row'} data-selected={selection.has(row.key) || undefined}>
                {manager && (
                  <input type="checkbox" className="teams-check" checked={selection.has(row.key)} disabled={!canPick}
                    aria-label={`Select ${row.email}`} onChange={() => toggle(row.key)} />
                )}
                <span className={row.kind === 'invite' ? 'teams-avatar is-waiting' : 'teams-avatar'} aria-hidden="true">{initials(row.email)}</span>
                <div className="teams-row-text">
                  <strong><span className="pv">{row.email}</span>{mine && <span className="teams-you">You</span>}</strong>
                  <small>{rowWhen(row)}</small>
                </div>
                <div className="teams-row-role">
                  {row.kind === 'invite' ? (
                    <span className="teams-role">Invited as {roleLabel(row.role)}</span>
                  ) : choices.length > 0 && !mine ? (
                    <span className="teams-menu-anchor">
                      <button type="button" className="teams-role-btn" aria-haspopup="listbox" data-picker="role" aria-expanded={menu === row.key}
                        aria-label={`Role for ${row.email}: ${roleLabel(row.role)}`} disabled={Boolean(pending)}
                        onClick={() => setMenu((open) => open === row.key ? null : row.key)}>
                        {pending === row.key ? 'Saving...' : roleLabel(row.role)}<CaretDown size={11} weight="bold" aria-hidden="true" />
                      </button>
                      {menu === row.key && (
                        <PickerMenu label={`Role for ${row.email}`} items={roleItems(choices)} selectedId={row.role} hideSearch portal align="right"
                          onClose={() => setMenu(null)} onChoose={(role) => setRole(row, role)} />
                      )}
                    </span>
                  ) : (
                    <span className="teams-role">{roleLabel(row.role)}</span>
                  )}
                </div>
                <div className="teams-row-actions">
                  {removable(row) && (armed === row.key ? (
                    <Confirm label={row.kind === 'invite' ? 'Revoke' : mine ? 'Leave team' : 'Remove'} busy={Boolean(pending)}
                      onConfirm={() => removeOne(row)} onCancel={() => setArmed(null)} />
                  ) : (
                    <button type="button" className="teams-btn is-quiet" disabled={Boolean(pending)} onClick={() => setArmed(row.key)}
                      aria-label={row.kind === 'invite' ? `Revoke the invite for ${row.email}` : mine ? 'Leave team' : `Remove ${row.email}`}>
                      {row.kind === 'invite' ? 'Revoke' : mine ? 'Leave' : 'Remove'}
                    </button>
                  ))}
                </div>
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
      {counts.all === 1 && manager && !inviting && (
        <p className="teams-hint" id={id + '-hint'}>Just you so far. Invite people, or open the team to your company’s domain in Settings.</p>
      )}
    </div>
  )
}
