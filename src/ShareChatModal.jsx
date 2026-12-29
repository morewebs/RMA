import { useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { CaretDown, X } from '@phosphor-icons/react'
import HandPicker from './HandPicker.jsx'
import MotionFold from './MotionFold.jsx'
import PickerMenu from './PickerMenu.jsx'
import { directoryAnswer, teamsProblem } from './cloud-teams.js'
import { useDialog } from './dialog-focus.js'
import { harnessLabel } from './harness-names.js'
import {
  handChoices, handWords, lastHands, lastTeam, readShare, rememberHands, rememberTeam, shareChat, shareProblem, sharingTeams, startingTeam, stopSharing,
} from './share-chat.js'
import { useBack } from './use-back.js'
import { seg } from './shape.js'
import './devices.css'
import './panels.css'
import './contextmenu.css'
import './rename-chat.css'
import './share-chat.css'

/**
 * Sharing a chat with a team: which team, what its people will see, and who of
 * them may carry it on. For a chat that is shared already it is where those
 * people change and where the sharing stops.
 *
 * `chat` is { id, title, harness }, `api` its computer's client, `where` the computer's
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
  // Which button is at work: 'share' or 'stop'.
  const [busy, setBusy] = useState('')
  const [members, setMembers] = useState(null)
  // The people ticked here, for the team they were ticked for.
  const [ticked, setTicked] = useState(null)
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
  const already = Boolean(shared && (!team || team.id === shared.team_id))
  const waiting = shared === undefined || !listed
  const name = already ? shared.team_name || team?.name : team?.name

  const teamId = team?.id ?? null
  useEffect(() => {
    if (!teamId) return undefined
    const controller = new AbortController()
    request('GET', `/${seg(teamId)}`, null, controller.signal)
      .then((detail) => { if (!controller.signal.aborted) setMembers({ teamId, rows: Array.isArray(detail?.members) ? detail.members : [] }) })
      // Without the list the chat can still be shared to read.
      .catch(() => {})
    return () => controller.abort()
  }, [request, teamId])
  const before = already ? (shared.hands ?? []).map((hand) => hand.account_id) : teamId ? lastHands(accountId, teamId) : []
  const people = !waiting && members?.teamId === teamId ? handChoices(members.rows, accountId, before) : null
  const chosen = ticked?.teamId === teamId ? ticked.ids : new Set(before)
  const hands = (people ?? []).filter((row) => chosen.has(row.account_id))
  const changed = already && people && (hands.length !== before.length || hands.some((row) => !before.includes(row.account_id)))

  const perform = async (kind) => {
    if (busy) return
    setBusy(kind)
    setProblem(null)
    try {
      if (kind === 'stop') await stopSharing(api, chat.id)
      else {
        const ids = hands.map((row) => row.account_id)
        const share = await shareChat(api, chat.id, team.id, ids.length || already ? ids : null)
        rememberTeam(accountId, team.id)
        if (ids.length && !Array.isArray(share.hands)) {
          // An older RMA there shares it to read and knows nothing of the rest.
          setShared({ ...share, hands: [] })
          setProblem(`The team can read this chat. To let someone continue it, update RMA on ${where}.`)
          setBusy('')
          return
        }
        if (people) rememberHands(accountId, team.id, ids)
      }
      onDone?.(kind === 'stop' ? null : team, kind === 'stop' ? [] : hands)
      onClose()
    } catch (error) {
      setProblem(shareProblem(error, where))
      setBusy('')
    }
  }

  const none = listed && !teams.length && !already
  return createPortal(
    <div className="dv-modal-backdrop" onMouseDown={(event) => { if (event.target === event.currentTarget) onClose() }}>
      <div className="dv-modal" ref={panelRef} tabIndex={-1} role="dialog" aria-modal="true" aria-label="Share with team">
        <div className="dv-modal-head">
          <h2 className="dv-modal-title">
            {none ? 'Share with team' : already ? <>Shared with <span className="pv">{name}</span></> : 'Share with team'}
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
                  disabled={Boolean(busy) || waiting} onClick={() => setChoosing((open) => !open)}>
                  <span className="pv">{team?.name}</span><CaretDown size={12} weight="bold" aria-hidden="true" />
                </button>
                {choosing && (
                  <PickerMenu label="Team" searchPlaceholder={`Search ${teams.length} teams`} portal hideSearch={teams.length <= 8} opener={opener.current}
                    items={teams.map((row) => ({ id: row.id, name: row.name, veiled: true }))} selectedId={team?.id}
                    onClose={() => setChoosing(false)} onChoose={(id) => { setPicked(id); setChoosing(false); setProblem(null) }} />
                )}
              </p>
            )}
            <p className="sh-mind">
              <strong className="pv">{name ?? 'Your team'}</strong> can read this chat live.{!already && ' Check it for passwords first.'}
            </p>
            <MotionFold open={Boolean(people?.length)}>
              {people?.length > 0 && (
                <HandPicker key={teamId} people={people} chosen={chosen} disabled={Boolean(busy)} onChange={(ids) => setTicked({ teamId, ids })} />
              )}
            </MotionFold>
          </div>
        )}
        <div className="sh-foot">
          <MotionFold open={hands.length > 0}>
            {hands.length > 0 && (
              <p className="sh-warning">
                <span className="pv">{handWords(hands)}</span> can run {harnessLabel(chat.harness) ?? 'the App'} on {where} and
                  see its commands and files. Keep {where === 'this computer' ? 'it' : where} on.
                </p>
            )}
          </MotionFold>
          {problem && <p className="cv-error-line" role="alert">{problem}</p>}
          <div className="ctx-modal-actions">
            <button type="button" className="pn-btn" onClick={onClose} disabled={Boolean(busy)}>{already ? 'Close' : 'Cancel'}</button>
            {none ? openTeams && !listed.length && (
              <button type="button" className="pn-btn rn-primary" onClick={() => { onClose(); openTeams() }}>Open Teams</button>
            ) : (
              <>
                {already && (
                  <button type="button" className="pn-btn pn-btn--danger" onClick={() => perform('stop')} disabled={Boolean(busy)}>
                    {busy === 'stop' ? 'Stopping...' : 'Stop sharing'}
                  </button>
                )}
                {(!already || people?.length > 0) && (
                  <button type="button" className="pn-btn rn-primary" onClick={() => perform('share')} disabled={Boolean(busy) || waiting || !team || (already && !changed)}>
                    {already ? busy === 'share' ? 'Saving...' : 'Save' : busy === 'share' ? 'Sharing...' : hands.length ? 'Share and hand over' : 'Share'}
                  </button>
                )}
              </>
            )}
          </div>
        </div>
      </div>
    </div>,
    document.body,
  )
}
