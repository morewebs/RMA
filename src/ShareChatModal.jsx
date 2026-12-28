import { useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { CaretDown, X } from '@phosphor-icons/react'
import PickerMenu from './PickerMenu.jsx'
import { directoryAnswer, teamsProblem } from './cloud-teams.js'
import { useDialog } from './dialog-focus.js'
import { lastTeam, readShare, rememberTeam, shareChat, shareProblem, sharingTeams, startingTeam, stopSharing } from './share-chat.js'
import { useBack } from './use-back.js'
import './devices.css'
import './panels.css'
import './contextmenu.css'
import './rename-chat.css'
import './share-chat.css'

/**
 * Sharing a chat with a team: which team, and what its people will see. For a
 * chat that is shared already it is where the sharing stops.
 *
 * `chat` is { id, title }, `api` its computer's client, `where` the computer's
 * name, `asked` the team this was opened for.
 */
export default function ShareChatModal({ chat, api, where, teams: directory, asked = null, onDone, onClose }) {
  useBack(true, onClose)
  const panelRef = useRef(null)
  useDialog(panelRef, onClose)
  const { accountId, request, openTeams } = directory
  const [listed, setListed] = useState(directory.teams)
  const [shared, setShared] = useState(undefined)
  const [picked, setPicked] = useState(asked)
  const [choosing, setChoosing] = useState(false)
  const [busy, setBusy] = useState(false)
  const [problem, setProblem] = useState(null)
  const opener = useRef(null)

  useEffect(() => { if (directory.teams) setListed(directory.teams) }, [directory.teams])
  useEffect(() => {
    if (directory.teams) return undefined
    const controller = new AbortController()
    request('GET', '', null, controller.signal).then(directoryAnswer)
      .then(({ teams }) => { if (!controller.signal.aborted) setListed(teams) })
      .catch((error) => { if (!controller.signal.aborted) setProblem(teamsProblem(error, true)) })
    return () => controller.abort()
    // Asked once, for a window that keeps no list of its own.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])
  useEffect(() => {
    const controller = new AbortController()
    readShare(api, chat.id, { signal: controller.signal })
      .then((share) => { if (!controller.signal.aborted) setShared(share) })
      .catch((error) => {
        if (controller.signal.aborted) return
        setShared(null)
        setProblem(shareProblem(error, where))
      })
    return () => controller.abort()
  }, [api, chat.id, where])

  const teams = sharingTeams(listed)
  const team = startingTeam(teams, { asked: picked, shared: shared?.team_id, last: lastTeam(accountId) })
  // A team this person has left meanwhile is not in the list any more.
  const stopping = Boolean(shared && (!team || team.id === shared.team_id))
  const waiting = shared === undefined || !listed
  const name = stopping ? shared.team_name || team?.name : team?.name

  const perform = async () => {
    if (busy) return
    setBusy(true)
    setProblem(null)
    try {
      if (stopping) await stopSharing(api, chat.id)
      else {
        await shareChat(api, chat.id, team.id)
        rememberTeam(accountId, team.id)
      }
      onDone?.(stopping ? null : team)
      onClose()
    } catch (error) {
      setProblem(shareProblem(error, where))
      setBusy(false)
    }
  }

  const none = listed && !teams.length && !stopping
  return createPortal(
    <div className="dv-modal-backdrop" onMouseDown={(event) => { if (event.target === event.currentTarget) onClose() }}>
      <div className="dv-modal" ref={panelRef} tabIndex={-1} role="dialog" aria-modal="true" aria-label="Share with team">
        <div className="dv-modal-head">
          <h2 className="dv-modal-title">
            {none ? 'Share with team' : stopping ? <>Shared with <span className="pv">{name}</span></> : 'Share with team'}
          </h2>
          <button className="dv-modal-close" onClick={onClose} title="Close"><X size={14} weight="bold" /></button>
        </div>
        {none ? (
          <p className="dv-modal-hint">
            {listed.length ? 'You are a viewer on your team. Viewers read shared chats, and members can share them.'
              : 'You are not on a team yet. Start one and invite people, then share this chat with them.'}
          </p>
        ) : (
          <div className="sh-words">
            {teams.length > 1 && (
              <p className="sh-team">
                <span>Team</span>
                <button ref={opener} type="button" className="pn-btn" data-picker="share-team" aria-haspopup="listbox" aria-expanded={choosing}
                  disabled={busy || waiting} onClick={() => setChoosing((open) => !open)}>
                  <span className="pv">{team?.name}</span><CaretDown size={12} weight="bold" aria-hidden="true" />
                </button>
                {choosing && (
                  <PickerMenu label="Team" searchPlaceholder={`Search ${teams.length} teams`} portal hideSearch={teams.length <= 8} opener={opener.current}
                    items={teams.map((row) => ({ id: row.id, name: row.name, veiled: true }))} selectedId={team?.id}
                    onClose={() => setChoosing(false)} onChoose={(id) => { setPicked(id); setChoosing(false); setProblem(null) }} />
                )}
              </p>
            )}
            <p>
              Everyone on <strong className="pv">{name ?? 'your team'}</strong> can read this chat live while {where} is on: its messages, their
              pictures and the names of the steps. Members can continue it in a copy of their own.
            </p>
            <p>Attached files, and whatever the steps read, ran or wrote, stay on {where}. moreweb keeps the chat&rsquo;s title, never its messages.</p>
            <p className="sh-mind">Messages are shared as they were written, so look for passwords and keys in them first.</p>
          </div>
        )}
        {problem && <p className="cv-error-line" role="alert">{problem}</p>}
        <div className="ctx-modal-actions">
          <button type="button" className="pn-btn" onClick={onClose} disabled={busy}>{stopping ? 'Close' : 'Cancel'}</button>
          {none ? openTeams && !listed.length && (
            <button type="button" className="pn-btn rn-primary" onClick={() => { onClose(); openTeams() }}>Open Teams</button>
          ) : (
            <button type="button" className={stopping ? 'pn-btn pn-btn--danger' : 'pn-btn rn-primary'} onClick={perform} disabled={busy || waiting || !name}>
              {stopping ? busy ? 'Stopping...' : 'Stop sharing' : busy ? 'Sharing...' : 'Share'}
            </button>
          )}
        </div>
      </div>
    </div>,
    document.body,
  )
}
