import { useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { X } from '@phosphor-icons/react'
import { requestApp } from './app-requests.js'
import { deviceName } from './cloud.js'
import { useDialog } from './dialog-focus.js'
import { harnessLabel } from './harness-names.js'
import { chatMoves, firstChoice, keepMachine, lastMachine, lookLines, machinesFor, moveShare, moveTrouble, moveWords, opening } from './machine-moves.js'
import { SystemMark } from './machines/parts.jsx'
import { openMoved } from './open-moved.js'
import { useConsole } from './state/console.jsx'
import { useBack } from './use-back.js'
import { useChatMove } from './use-move-away.js'
import './devices.css'
import './panels.css'
import './contextmenu.css'
import './move-away.css'

const PATIENCE = { timeoutMs: 65_000 }

/**
 * What would happen on the chosen machine: asked for as it is chosen, and
 * again when the chat stops or starts to work. Answers null while it is not
 * known, else `{ seen }` or `{ error }`.
 */
function useLook({ api, own, chat, from, to, here, status, tries }) {
  const [answers, setAnswers] = useState({})
  const asked = `${status} ${tries}`
  useEffect(() => {
    if (!to) return undefined
    const controller = new AbortController()
    const path = `/sessions/${encodeURIComponent(chat)}/move/look`
    const take = (answer) => { if (!controller.signal.aborted) setAnswers((now) => ({ ...now, [to]: { ...answer, asked } })) }
    // So far only to say where the chat would land.
    const letIn = here ? own.call('POST', '/moves/expect', { from, chat, for: 'look' }) : Promise.resolve()
    letIn.then(() => api.call('POST', path, { machine: to }, { ...PATIENCE, signal: controller.signal }))
      .then((seen) => take({ seen }), (error) => take({ error }))
    return () => controller.abort()
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chat, from, to, here, asked])
  const answer = answers[to]
  return answer?.asked === asked ? answer : null
}

export default function MoveAwayModal({ chat, onClose }) {
  const { apiFor, devices, thisDevice, chats, sessions, capabilities, takeSession } = useConsole()
  const panelRef = useRef(null)
  useBack(true, onClose)
  useDialog(panelRef, onClose)

  const of = (device) => apiFor(device && device !== thisDevice ? device : null)
  const row = (sessions ?? []).find((each) => each.id === chat.id)
  const from = chat.executor ?? thisDevice
  const source = { id: from, name: from === thisDevice ? 'this computer' : deviceName(devices, from) }
  const app = harnessLabel(chat.harness ?? row?.harness, capabilities?.harnesses)
  const machines = machinesFor(devices, { from: chat.executor, thisDevice })
  const move = useChatMove(chat.id)
  const [picked, setPicked] = useState(null)
  // The first that can be reached, also when that is only a moment from now.
  const first = move?.to ?? firstChoice(machines, lastMachine())
  useEffect(() => { if (first) setPicked((now) => now ?? first) }, [first])
  const [starting, setStarting] = useState(false)
  const [refused, setRefused] = useState(null)
  const [tries, setTries] = useState(0)
  const [opens, setOpens] = useState(null)

  const failed = move?.step === 'failed'
  const under = move && !failed
  const to = machines.find((machine) => machine.id === (under ? move.to : picked ?? first)) ?? null
  const status = chats[chat.id]?.status ?? row?.status ?? null
  const look = useLook({
    api: of(chat.executor), own: apiFor(null), chat: chat.id, from, to: under ? null : to?.id ?? null, here: Boolean(to?.here), status, tries,
  })
  const error = refused ?? (failed && move.to === to?.id ? { status: 409, code: move.code, message: move.error } : null) ?? look?.error
  const trouble = error && to ? moveTrouble(error, { to, from: source, app }) : null

  useEffect(() => chatMoves.watch(chat.id), [chat.id])
  // Closed without a move, this computer lets nothing in.
  const asks = useRef(null)
  asks.current = () => {
    if (!to?.here || starting || under) return
    void apiFor(null).call('POST', '/moves/expect', { from, chat: chat.id, for: 'nothing' }).catch(() => { /* It runs out by itself. */ })
  }
  useEffect(() => () => asks.current(), [])
  // The buttons changed under the keyboard, which goes on where they are.
  const stage = `${under ? 'under' : trouble ? 'trouble' : 'asks'} ${Boolean(move?.unsure)} ${starting}`
  const wasAt = useRef(stage)
  useEffect(() => {
    if (wasAt.current === stage) return
    wasAt.current = stage
    const panel = panelRef.current
    if (panel && (!panel.contains(document.activeElement) || document.activeElement === panel)) (panel.querySelector('.ctx-modal-actions button:not(:disabled)') ?? panel).focus({ preventScroll: true })
  }, [stage])
  // It is there: this window gives way to the chat it became.
  const there = move?.step === 'done' ? move.there : null
  useEffect(() => {
    if (!there) return undefined
    let left = false
    void openMoved({ device: move.to, chat: there }, { api: of(move.to), from: chat.id }).then((opened) => {
      if (left) return
      if (opened) onClose()
      else setOpens('failed')
    })
    return () => { left = true }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [there])

  const pick = (id) => {
    setPicked(id)
    setRefused(null)
    chatMoves.forget(chat.id)
  }
  const again = () => {
    setRefused(null)
    chatMoves.forget(chat.id)
    setTries((n) => n + 1)
  }
  const start = async () => {
    setStarting(true)
    setRefused(null)
    try {
      await chatMoves.start({ chat: chat.id, title: chat.title, harness: chat.harness, from: chat.executor, to: to.id, name: to.name })
      keepMachine(to.id)
    } catch (err) {
      setRefused(err)
    } finally {
      setStarting(false)
    }
  }
  const callOff = async () => {
    setStarting(true)
    try {
      const session = await chatMoves.callOff(chat.id)
      if (!session) return
      takeSession(chat.id, { ...session, executor: session.executor ?? chat.executor ?? null })
      setTries((n) => n + 1)
    } catch (err) {
      setRefused(err)
    } finally {
      setStarting(false)
    }
  }
  const stay = async () => {
    setStarting(true)
    try {
      const session = await chatMoves.stay(chat.id, chat.executor)
      takeSession(chat.id, { ...session, executor: session.executor ?? chat.executor ?? null })
      onClose()
    } catch (err) {
      setRefused(err)
      setStarting(false)
    }
  }
  const toMachines = () => {
    onClose()
    requestApp('machine', { id: trouble.machine })
  }

  let says
  if (under) {
    const share = moveShare(move)
    says = <div className="ma-way">
      <p role="status">{there ? opens === 'failed' ? <>It is on <span className="pv">{to?.name ?? move.name}</span> now. Open it from the list.</> : 'Opening the chat'
        : moveWords(move, { to: to?.name ?? move.name, from: source.name })}</p>
      <div className="ma-bar" role="progressbar" aria-label="How far the move is" aria-valuemin={0} aria-valuemax={100}
        aria-valuenow={move.step === 'packing' ? undefined : Math.round(share * 100)}><i style={{ scale: `${share} 1` }} /></div>
      {refused ? <p className="ma-problem" role="alert">{moveTrouble(refused, { to: to ?? { id: move.to, name: move.name }, from: source, app }).text}</p>
        : !there && <p className="ma-quiet">{move.unsure ? 'RMA keeps asking, and nothing is lost. Continue here if you do not want to wait: then there may be two chats.' : 'You can close this window. The move goes on, and the chat stays here until it is over there.'}</p>}
    </div>
  } else if (trouble) {
    says = <div className="ma-way">
      <p className="ma-problem pv" role="alert">{trouble.text}</p>
      {trouble.action && <button type="button" className="dv-act ma-help" onClick={toMachines}>{trouble.action}</button>}
    </div>
  } else if (look?.seen) {
    says = <dl className="ma-lines">
      {lookLines(look.seen, { app }).map(({ label, before, path, text, tone }) => (
        <div key={label || path}>
          <dt>{label}</dt>
          <dd data-tone={tone}>{before}{path && <span className="ma-path pv">{path}</span>}{path && text ? ', ' : ''}{text}</dd>
        </div>
      ))}
    </dl>
  } else if (to) {
    says = <p className="ma-quiet ma-late" key={to.id}>Asking <span className="pv">{to.name}</span></p>
  } else {
    says = <p className="ma-quiet">None of your other machines is online.</p>
  }

  return createPortal(
    <div className="dv-modal-backdrop ma-backdrop" onMouseDown={(e) => { if (e.target === e.currentTarget) onClose() }}>
      <div className="dv-modal ma-modal" ref={panelRef} tabIndex={-1} role="dialog" aria-modal="true" aria-label="Move to another machine">
        <div className="dv-modal-head">
          <h2 className="dv-modal-title">Move to another machine</h2>
          <button type="button" className="dv-modal-close" onClick={onClose} title="Close">
            <X size={14} weight="bold" />
          </button>
        </div>
        <p className="dv-modal-hint pv">{chat.title}</p>
        <fieldset className="ma-machines" data-under={under ? '' : undefined} disabled={Boolean(under) || starting}>
          <legend className="ma-hidden">Machine</legend>
          {machines.map((machine) => (
            <label key={machine.id} data-off={!machine.online || machine.keyChanged || undefined}>
              <input type="radio" name="ma-machine" value={machine.id} checked={machine.id === to?.id} data-dialog-initial={machine.id === to?.id ? '' : undefined}
                disabled={!machine.online || machine.keyChanged} onChange={() => pick(machine.id)} />
              <SystemMark device={machine} size={18} />
              <span className="ma-name pv">{opening(machine.name)}</span>
              {(machine.keyChanged || !machine.online) && <span className="ma-note">{machine.keyChanged ? 'Its key changed' : 'Offline'}</span>}
            </label>
          ))}
        </fieldset>
        <div className="ma-says">{says}</div>
        <div className="ctx-modal-actions">
          {under ? <>
            {!there && (move.unsure
              ? <button type="button" className="pn-btn" onClick={stay} disabled={starting}>Continue here</button>
              : <button type="button" className="pn-btn" onClick={callOff} disabled={starting || move.step === 'opening'}>Call off</button>)}
            <button type="button" className="pn-btn" onClick={onClose}>Close</button>
          </> : <>
            <button type="button" className="pn-btn" onClick={onClose}>Cancel</button>
            {trouble
              ? <button type="button" className="pn-btn" onClick={again}>Try again</button>
              : <button type="button" className="ma-go" onClick={start} disabled={!look?.seen || starting}>
                {to ? <>Move to <span className="pv">{to.name}</span></> : 'Move'}
              </button>}
          </>}
        </div>
      </div>
    </div>,
    document.body,
  )
}
