// Race: one prompt into two to four Apps, each chat in its own pane, so
// "which model does this better" is a look rather than six manual chats.
//
// The modal starts the Apps (it owns the prompt and the picks) and hands the
// chat ids up once they settle; the window's layout is the shell's, so App
// opens the panes from race.js's plan. The rules - what is offered, what is
// refused, how the Apps start together and what a retry may do - live in
// race.js, and this only renders them, so a refusal is decided before a
// single chat is created.

import { useEffect, useRef, useState } from 'react'
import { X } from '@phosphor-icons/react'
import { useConsole } from './state/console.jsx'
import { workspaceName } from './state/reducer.js'
import { useBack } from './use-back.js'
import { useDialog } from './dialog-focus.js'
import { HarnessMark } from './brand-marks.jsx'
import { harnessName } from './harness-names.js'
import MotionFold from './MotionFold.jsx'
import Toggle from './Toggle.jsx'
import {
  RACE_MAX,
  racePlan,
  raceSummary,
  racePlace,
  racerBusy,
  lateCreate,
  putAwayLateChat,
  racersFor,
  retryable,
  runRace,
  startRacer,
} from './race.js'
import './devices.css'
import './panels.css'
import './contextmenu.css'
import './race.css'
import { errorCopy } from './error-copy.js'

// The sentence each refusal prints. race.js decides why; this says it in words
// the console already uses (numbers, plain sentences, no jargon).
function refusalText(refusal) {
  if (!refusal) return null
  // The list below already says this one, where the Apps would be.
  if (refusal.code === 'no-harnesses') return null
  if (refusal.code === 'too-few' || refusal.code === 'too-many') return 'Pick two to four apps.'
  if (refusal.code === 'no-prompt') return 'Write the prompt every app should answer.'
  if (refusal.code === 'no-panes') {
    return refusal.free === 1
      ? 'Only one pane is free, so a race cannot open a second chat. Close a pane first.'
      : `This window already holds ${RACE_MAX} panes. Close one to race.`
  }
  if (refusal.code === 'not-enough-panes') {
    const names = refusal.missing.join(' and ')
    return `Only ${refusal.free} pane${refusal.free === 1 ? '' : 's'} left, so ${names} cannot be added. Close a pane first.`
  }
  return null
}

// What an App's row says once the race has begun: one or two words, so the
// row keeps the height its switch gave it.
function stateWords(racer) {
  if (racer.state === 'creating') return 'Starting…'
  if (racer.state === 'sending') return 'Sending…'
  if (racer.state === 'started') return 'Started'
  if (racer.state === 'cancelled') return 'Cancelled'
  if (racer.state === 'failed') return racer.id ? 'Prompt not sent' : 'Did not start'
  return 'Waiting'
}

export default function RaceModal({ free, focusChat = null, onClose, onStarted }) {
  const { apiFor, capabilities, capabilitiesFor, lastCapabilities, devices, createChat, sendPrompt, stopChat, setChatArchived, chats, sessions, thisDevice } =
    useConsole()
  const panelRef = useRef(null)
  const [prompt, setPrompt] = useState('')
  // The Apps, in the order they were switched on: that order is the order
  // the panes open in, so the first one picked reads leftmost.
  const [chosen, setChosen] = useState([])
  // The race once Start was pressed: one racer per App, in the order picked.
  // The ref is the copy the async steps read, so a retry that settles sees
  // what the others did meanwhile rather than the list it started from.
  const [run, setRun] = useState(null)
  const runRef = useRef(null)
  // The prompt the race started with: a retry sends exactly that.
  const textRef = useRef('')
  // Where it started: a retry goes to the same place.
  const placeRef = useRef(null)
  // Called off: a chat that comes up after this is stopped, not shown.
  const cancelledRef = useRef(false)
  // The chats whose panes the shell has opened, so none is opened twice.
  const openedRef = useRef(new Set())
  // The shell's latest callbacks: a race settles long after the click that
  // started it, and the layout it opens panes in must be the current one.
  const shellRef = useRef({ onStarted, onClose })
  shellRef.current = { onStarted, onClose }

  const busy = run?.some(racerBusy) ?? false
  const starting = run?.filter(racerBusy).length ?? 0

  // A chat that came up after the race was called off never had the prompt:
  // it is stopped and put away, not left running empty.
  const discard = async (id) => {
    try {
      await stopChat(id)
    } finally {
      await setChatArchived(id, true)
    }
  }
  // A create whose answer never came back may still bring its chat up once
  // the dialog is gone, so leaving asks after it a little longer.
  const putAwayLate = (requestId) => {
    void putAwayLateChat(requestId, { receipt: (id) => apiFor(placeRef.current?.machine ?? null).receipt(id), discard })
  }
  const leave = () => {
    for (const racer of runRef.current ?? []) {
      const late = lateCreate(racer)
      if (late) putAwayLate(late)
    }
    onClose()
  }

  // Nothing closes by accident while Apps are starting: Escape and the
  // backdrop wait, and Cancel is the one way out, which says what it does.
  useBack(!busy, leave)
  useDialog(panelRef, () => {
    if (!busy) leave()
  })

  // Where every race chat starts: beside the chat in focus, in its folder and
  // on its machine, said out loud so the answer is never a surprise. It is
  // fixed when the race starts: the race's own panes take the focus as they
  // open, and a retry must start where the others did.
  const record = focusChat
    ? (chats?.[focusChat] ?? (sessions ?? []).find((session) => session.id === focusChat) ?? null)
    : null
  const focusPlace = racePlace(record, thisDevice)
  const { workspace, machine } = placeRef.current ?? focusPlace
  const machineName = machine ? devices?.find(({ id }) => id === machine)?.name ?? 'its machine' : null
  // Another machine's Apps: what it answered last, until it answers now.
  const [asked, setAsked] = useState({ machine: null, caps: null })
  useEffect(() => {
    if (!machine) return
    let left = false
    void capabilitiesFor(machine).then((caps) => { if (!left) setAsked({ machine, caps }) })
    return () => { left = true }
  }, [machine, capabilitiesFor])
  const answered = !machine || asked.machine === machine
  const apps = (machine ? (answered && asked.caps) || lastCapabilities(machine) : capabilities)?.harnesses ?? null

  const plan = racePlan({
    offerable: apps ?? [],
    chosen,
    // The shell passes the window's free panes; with no number the roomiest
    // answer is assumed, and the plan still refuses on every other ground.
    free: free ?? RACE_MAX,
    prompt,
  })
  const refusal = refusalText(plan.refusal)
  const summary = run ? raceSummary(run, { free: free ?? RACE_MAX, nameOf: harnessName }) : null
  const failed = run?.filter((racer) => racer.state === 'failed') ?? []
  // Retrying every App that failed needs a pane for each one without a chat.
  const panesWanted = failed.filter((racer) => racer.id == null).length
  const canRetryAll = !busy && failed.length > 0 && panesWanted <= (free ?? RACE_MAX)

  const commit = (next) => {
    runRef.current = next
    setRun(next)
  }
  const place = (racer) => {
    if (cancelledRef.current || !runRef.current) return
    commit(runRef.current.map((one) => (one.harness === racer.harness ? racer : one)))
  }

  // Hand the shell the chats that have no pane yet, in the order picked. A
  // chat whose prompt did not send is there too: it is a chat the person can
  // see and retry in.
  const openPanes = (racers) => {
    const ids = (racers ?? [])
      .filter((racer) => racer.id != null && racer.state !== 'cancelled' && !openedRef.current.has(racer.id))
      .map((racer) => racer.id)
    for (const id of ids) openedRef.current.add(id)
    if (ids.length > 0) shellRef.current.onStarted(ids)
  }

  const steps = {
    // The chat first, its prompt second: a prompt that fails then leaves a
    // chat the person can see and retry in, rather than a session created off
    // screen with nothing in it.
    create: async (harness, requestId) => {
      try {
        return await createChat('', placeRef.current?.workspace ?? null, harness, null, false, null, null, {
          requestId, deviceId: placeRef.current?.machine ?? null, synced: Boolean(placeRef.current?.machine),
        })
      } catch (err) {
        // Called off while it booted, and no answer: nobody is left to retry it.
        if (cancelledRef.current && err?.requestId) putAwayLate(err.requestId)
        throw err
      }
    },
    prompt: (id, text, requestId) => sendPrompt(id, text, [], [], { requestId }),
    cancelled: () => cancelledRef.current,
    discard,
    onRacer: place,
    describe: errorCopy,
  }

  const settle = () => {
    if (cancelledRef.current) return
    const racers = runRef.current ?? []
    openPanes(racers)
    if (racers.length > 0 && racers.every((racer) => racer.state === 'started')) shellRef.current.onClose()
  }

  const toggle = (id) => {
    if (run) return
    setChosen((current) =>
      current.includes(id) ? current.filter((other) => other !== id) : [...current, id],
    )
  }

  const start = async () => {
    if (run || !plan.canStart) return
    textRef.current = String(prompt).trim()
    placeRef.current = focusPlace
    const racers = racersFor(plan.chosen)
    commit(racers)
    // Every App starts at once: one slow boot holds up no other, and the
    // first failure stops nothing.
    const done = await runRace(racers, textRef.current, steps)
    if (cancelledRef.current) return
    commit(done)
    settle()
  }

  // A retry starts from the racer as it stands now (its chat, and the request
  // ids of a step whose outcome is unknown), never from the row's last render.
  const retry = async (harnesses) => {
    const current = runRef.current ?? []
    if (current.some(racerBusy)) return
    const racers = current.filter((racer) => harnesses.includes(racer.harness) && racer.state === 'failed')
    await Promise.all(racers.map((racer) => startRacer(racer, textRef.current, steps)))
    settle()
  }
  const retryOne = (racer) => retry([racer.harness])
  const retryAll = () => retry(failed.map((racer) => racer.harness))

  // Before a race this is the dialog's Cancel; during one it calls off the
  // Apps still booting (each is stopped as it comes up) and keeps the ones
  // already up, whose panes open as the dialog goes.
  const cancel = () => {
    if (runRef.current?.some(racerBusy)) {
      cancelledRef.current = true
      openPanes(runRef.current)
    }
    leave()
  }

  const line = run ? summary.text : (refusal ?? '')
  const failures = summary?.failures ?? []

  return (
    <div
      className="dv-modal-backdrop"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget && !busy) leave()
      }}
    >
      <div
        className="dv-modal race-modal"
        ref={panelRef}
        tabIndex={-1}
        role="dialog"
        aria-modal="true"
        aria-label="Race a prompt across apps"
      >
        <div className="dv-modal-head">
          <h2 className="dv-modal-title">Race a prompt across apps</h2>
          <button className="dv-modal-close" onClick={leave} disabled={busy} title="Close">
            <X size={14} weight="bold" />
          </button>
        </div>
        <p className="dv-modal-hint">
          One prompt, one chat per app, side by side, so the answers compare at a glance.
          {' Each starts in '}
          {workspace ? <span className="pv">{workspaceName(workspace)}</span> : machine ? 'the home folder' : 'your home folder'}
          {machine && <> on <span className="pv">{machineName}</span></>}.
        </p>

        <label className="race-field">
          <span className="race-field-label">Prompt</span>
          <textarea
            className="race-prompt"
            value={prompt}
            onChange={(e) => setPrompt(e.target.value)}
            placeholder="What should every app answer?"
            rows={3}
            autoFocus
            disabled={run != null}
            spellCheck={false}
          />
        </label>

        <div className="race-label-row">
          <span>Apps</span>
          <span className="race-label-val">
            {plan.count} of {plan.offerable.length} chosen
          </span>
        </div>
        <div className="race-list">
          {plan.offerable.length === 0 && (
            <p className="race-empty" role="status">
              {apps ? 'No app is installed on this machine yet.'
                : answered ? <><span className="pv">{machineName}</span> did not answer.</>
                  : <>Asking <span className="pv">{machineName}</span> which apps it has</>}
            </p>
          )}
          {plan.offerable.map((harness) => {
            const racer = run?.find((one) => one.harness === harness.id) ?? null
            return (
              <div key={harness.id} className="race-row">
                <HarnessMark harness={harness.id} size={15} />
                <span className="race-name pv">{harness.name}</span>
                {racer ? (
                  <span className="race-outcome">
                    <span
                      key={racer.state}
                      className={`race-state is-${racer.state}`}
                      title={racer.state === 'failed' ? (racer.message ?? undefined) : undefined}
                    >
                      {stateWords(racer)}
                    </span>
                    {racer.state === 'failed' && (
                      <button
                        type="button"
                        className="race-retry"
                        onClick={() => retryOne(racer)}
                        disabled={busy || !retryable(racer, { free: free ?? RACE_MAX })}
                        aria-label={`Retry ${harness.name}`}
                      >
                        Retry
                      </button>
                    )}
                  </span>
                ) : (
                  <Toggle
                    checked={chosen.includes(harness.id)}
                    onChange={() => toggle(harness.id)}
                    label={harness.name}
                    disabled={run != null}
                  />
                )}
              </div>
            )
          })}
        </div>

        {/* Two lines, always there, so a refusal clearing, a race starting
            or a long sentence never moves the buttons; the reasons a race
            left out ease open under it. */}
        <p className="race-note" role="status">
          {line}
        </p>
        <MotionFold open={failures.length > 0}>
          {failures.length > 0 && (
            <ul className="race-failures">
              {failures.map((failure) => (
                <li key={failure.harness} className="race-failure">
                  <span className="race-failure-name">{failure.name}</span>
                  <span className="race-failure-reason">{failure.reason}</span>
                </li>
              ))}
            </ul>
          )}
        </MotionFold>

        <div className="ctx-modal-actions">
          <button
            type="button"
            className="pn-btn"
            onClick={cancel}
            title={busy ? 'Stop the chats that are still starting, and keep the ones that are up' : undefined}
          >
            {run && !busy ? 'Close' : 'Cancel'}
          </button>
          {run && !busy && failed.length > 0 ? (
            <button type="button" className="pn-btn race-start" onClick={retryAll} disabled={!canRetryAll}>
              {failed.length === 1 ? `Retry ${harnessName(failed[0].harness)}` : `Retry ${failed.length} apps`}
            </button>
          ) : (
            <button
              type="button"
              className="pn-btn race-start"
              onClick={start}
              disabled={run != null || !plan.canStart}
              aria-busy={busy || undefined}
            >
              {busy
                ? `Starting ${starting} chat${starting === 1 ? '' : 's'}…`
                : plan.count >= 2
                  ? `Start ${plan.count} chats`
                  : 'Start'}
            </button>
          )}
        </div>
      </div>
    </div>
  )
}
