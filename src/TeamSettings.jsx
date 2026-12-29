import MotionFold from './MotionFold.jsx'
import { useId, useState } from 'react'
import { X } from '@phosphor-icons/react'
import { mayRemove, roleLabel } from './cloud-teams.js'
import { seg } from './shape.js'
import { useTeamAction } from './use-team.js'

// A note eases open under the setting it answers, so nothing below jumps.
function Note({ notice, at, onClose }) {
  const open = notice?.at === at
  return (
    <div className="teams-note-slot">
      <MotionFold open={open}>
        {open && (
          <p className={notice.problem ? 'teams-notice is-problem' : 'teams-notice'} role="status">
            <span>{notice.text}</span>
            <button type="button" className="teams-icon-btn" aria-label="Dismiss" onClick={onClose}><X size={13} aria-hidden="true" /></button>
          </p>
        )}
      </MotionFold>
    </div>
  )
}

export default function TeamSettings({ detail, path, request, self, refresh, reload }) {
  const id = useId()
  const role = detail.role
  const owner = role === 'owner'
  const editor = !detail.locked && (owner || role === 'admin')
  const members = detail.members ?? []
  const owners = members.filter((row) => row.role === 'owner').length
  const me = members.find((row) => row.email.toLowerCase() === self?.toLowerCase())
  const selfDomain = self?.split('@')[1]?.toLowerCase() ?? ''
  const [name, setName] = useState(detail.name)
  const [domain, setDomain] = useState(detail.domain ?? '')
  const [joinRole, setJoinRole] = useState(detail.join_role ?? 'member')
  const [armed, setArmed] = useState(null)
  const { pending, notice, setNotice, run } = useTeamAction(path, { refresh, reload })
  const [team, setTeam] = useState(path)
  if (team !== path) {
    setTeam(path)
    setName(detail.name)
    setDomain(detail.domain ?? '')
    setJoinRole(detail.join_role ?? 'member')
    setArmed(null)
  }
  const close = () => setNotice(null)
  const typedDomain = domain.trim().replace(/^@/, '').toLowerCase()
  const domainChanged = typedDomain !== (detail.domain ?? '') || joinRole !== (detail.join_role ?? 'member')

  const rename = (event) => {
    event.preventDefault()
    if (!name.trim() || name.trim() === detail.name) return
    run('name', () => request('PATCH', path, { name: name.trim() }), { at: 'name', done: () => 'Saved the team name.' })
  }
  const saveDomain = (event) => {
    event.preventDefault()
    if (!domainChanged) return
    run('domain', () => request('PATCH', path, typedDomain ? { domain: typedDomain, join_role: joinRole } : { domain: null }), {
      at: 'domain',
      done: () => typedDomain ? `Anyone with a verified ${typedDomain} email can now join as a ${roleLabel(joinRole).toLowerCase()}.` : 'Only invited people can join now.',
    })
  }
  const leave = () => run('leave', () => request('DELETE', path + '/members/' + seg(me.account_id)), {
    at: 'danger', leaving: true,
  }).finally(() => setArmed(null))
  const destroy = () => run('delete', () => request('DELETE', path), { at: 'danger', leaving: true }).finally(() => setArmed(null))

  return (
    <div className="teams-settings-tab">
      <form className="teams-setting" onSubmit={rename} aria-labelledby={id + '-name'}>
        <div className="teams-setting-text">
          <h3 id={id + '-name'}>Team name</h3>
          <p>{editor || detail.locked ? 'Everyone on the team sees this name.' : 'Owners and admins can rename the team.'}</p>
        </div>
        <div className="teams-setting-control">
          <input className="teams-field" value={name} maxLength={80} disabled={!editor || pending === 'name'} aria-labelledby={id + '-name'}
            onChange={(event) => setName(event.target.value)} />
          {editor && (
            <button type="submit" className="teams-btn" disabled={pending === 'name' || !name.trim() || name.trim() === detail.name}>
              {pending === 'name' ? 'Saving...' : 'Save'}
            </button>
          )}
        </div>
        <Note notice={notice} at="name" onClose={close} />
      </form>

      <form className="teams-setting" onSubmit={saveDomain} aria-labelledby={id + '-domain'}>
        <div className="teams-setting-text">
          <h3 id={id + '-domain'}>Company domain</h3>
          <p>
            {detail.domain
              ? <>Anyone with a verified <span className="pv">{detail.domain}</span> email sees this team under Teams and can join as a {roleLabel(detail.join_role ?? 'member').toLowerCase()}, without an invitation.</>
              : 'Let everyone with a verified email at your company join without an invitation. Public mail providers can’t be used.'}
            {editor && owner && !detail.domain && selfDomain && <> You can use <span className="pv">{selfDomain}</span>, the domain of your own verified email.</>}
            {!owner && ' Only an owner can change this.'}
          </p>
        </div>
        {editor && owner && (
          <div className="teams-setting-control is-stacked">
            <div className="teams-domain-row">
              <span className="teams-domain-at" aria-hidden="true">@</span>
              <input className="teams-field" value={domain} placeholder={selfDomain || 'company.com'} spellCheck={false} autoComplete="off"
                aria-label="Company domain" disabled={pending === 'domain'} onChange={(event) => setDomain(event.target.value)} />
            </div>
            <fieldset className="teams-radios">
              <legend>Joins as</legend>
              {['member', 'viewer'].map((option) => (
                <label key={option}>
                  <input type="radio" name={id + '-join'} checked={joinRole === option} onChange={() => setJoinRole(option)} />
                  <span>{roleLabel(option)}</span>
                </label>
              ))}
            </fieldset>
            <div className="teams-setting-actions">
              <button type="submit" className="teams-btn is-primary" disabled={pending === 'domain' || !domainChanged}>
                {pending === 'domain' ? 'Saving...' : typedDomain || !detail.domain ? 'Save' : 'Turn off'}
              </button>
            </div>
          </div>
        )}
        <Note notice={notice} at="domain" onClose={close} />
      </form>

      <section className="teams-setting is-danger" aria-labelledby={id + '-danger'}>
        <div className="teams-setting-text">
          <h3 id={id + '-danger'}>{owner ? 'Leave or delete' : 'Leave'}</h3>
          <p>
            {me && !mayRemove(self, role, me, owners)
              ? 'You’re the only owner. Make someone else an owner in People before you leave.'
              : 'Leaving removes your access to this team. Someone can invite you back.'}
            {owner && ' Deleting removes the team, its invitations and its App guidance for everyone.'}
          </p>
        </div>
        <div className="teams-setting-control">
          {armed ? (
            <span className="teams-confirm">
              <button type="button" className="teams-btn is-danger" disabled={Boolean(pending)} onClick={armed === 'delete' ? destroy : leave}>
                {armed === 'delete' ? `Delete ${detail.name}` : 'Leave team'}
              </button>
              <button type="button" className="teams-btn" onClick={() => setArmed(null)}>Cancel</button>
            </span>
          ) : (
            <>
              {me && mayRemove(self, role, me, owners) && (
                <button type="button" className="teams-btn" disabled={Boolean(pending)} onClick={() => setArmed('leave')}>Leave team</button>
              )}
              {owner && (
                <button type="button" className="teams-btn is-danger" disabled={Boolean(pending)} onClick={() => setArmed('delete')}>Delete team</button>
              )}
            </>
          )}
        </div>
        <Note notice={notice} at="danger" onClose={close} />
      </section>
    </div>
  )
}
