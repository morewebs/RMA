// One machine: what it does now, what it has, and what can be done with it.
// The same page on a wide window and on a phone, where it slides in over the list.

import { useEffect, useRef, useState } from 'react'
import { flushSync } from 'react-dom'
import { CaretLeft } from '@phosphor-icons/react'
import DeviceActions from '../../DeviceActions.jsx'
import { useDialog } from '../../dialog-focus.js'
import { errorCopy } from '../../error-copy.js'
import { chatTitle } from '../../shape.js'
import { useConsole } from '../../state/console.jsx'
import { useBack } from '../../use-back.js'
import CommandText from './CommandText.jsx'
import MachineApps from './MachineApps.jsx'
import { onEscape, useKeptFocus } from './keep-focus.js'
import { UpdateAction } from './UpdateAction.jsx'
import { LINUX_RESTART, diskLow, handUpdate, machineLine, machineName, offlineHelp, riskLines, size, systemName } from './machine-line.js'
import { canKeep } from './this-computer.js'
import { readLog, renameMachine, restartMachine } from './use-machines.js'

const RESTART_MS = 60_000

function Part({ title, children }) {
  return (
    <section className="mc-part">
      <h2>{title}</h2>
      <div>{children}</div>
    </section>
  )
}

/** Where this computer's own chats can be started from, and whether RMA stays on for them. */
export function KeepAvailable({ device, kept, onKeep, onKept = null, quiet = false }) {
  const { setDeviceKind } = useConsole()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState(null)
  const machine = device.kind === 'machine'
  const stop = async () => {
    await setDeviceKind(device.id, 'desktop')
    if (kept) await onKeep(false)
  }
  const run = (work) => async () => {
    setBusy(true)
    setError(null)
    try {
      await work()
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setBusy(false)
    }
  }
  const keep = run(async () => {
    if (!machine) await setDeviceKind(device.id, 'machine')
    if (canKeep && !(await onKeep(true))) { setError('This computer did not let RMA start by itself. It is available while RMA is open.'); return }
    onKept?.({ device, wasMachine: machine })
  })
  const offer = (!machine || kept === false) && (
    <button type="button" className="mc-do" disabled={busy} onClick={keep}>{canKeep ? 'Keep it available' : 'Let other devices use it'}</button>
  )
  if (quiet) return <>{error && <span className="mc-problem" role="alert">{error}</span>}{offer}</>
  return (
    <>
      <p>{!machine ? 'They cannot run chats here.'
        : kept ? 'They can run chats here whenever this computer is on and you are signed in to it.'
          : 'They can run chats here while RMA is open.'}</p>
      {canKeep && offer && <p>Keep it available {machine ? '' : 'lets them run chats here, '}starts RMA when you sign in to this computer{machine ? ' and' : ', and'} leaves it in the tray when you close its window.</p>}
      <div className="mc-actions">
        {offer}
        {machine && kept && <button type="button" className="mc-do" disabled={busy} onClick={run(() => onKeep(false))}>Only while RMA is open</button>}
        {machine && <button type="button" className="mc-do" disabled={busy} onClick={run(stop)}>Stop letting them</button>}
      </div>
      {error && <p className="mc-problem" role="alert">{error}</p>}
    </>
  )
}

function Rename({ name, onSave, onDone }) {
  const [value, setValue] = useState(name)
  const [error, setError] = useState(null)
  const [busy, setBusy] = useState(false)
  const save = async (event) => {
    event.preventDefault()
    const next = value.trim()
    if (!next || next === name) { onDone(); return }
    setBusy(true)
    try {
      await onSave(next)
      onDone()
    } catch (err) {
      setError(errorCopy(err))
      setBusy(false)
    }
  }
  return (
    <form className="mc-rename" onSubmit={save} onKeyDown={onEscape(onDone)}>
      <input aria-label="Machine name" value={value} maxLength={64} autoFocus onFocus={(event) => event.target.select()} onChange={(event) => setValue(event.target.value)} />
      <button type="submit" className="mc-do" disabled={busy}>Save</button>
      <button type="button" className="mc-do is-quiet" onClick={onDone}>Cancel</button>
      {error && <p className="mc-problem" role="alert">{error}</p>}
    </form>
  )
}

function Body({ device, entry, chats, here, kept, onKeep, refresh, web, embedded, back, headingRef, activeMachineId, onPickMachine, onOpenChat, onNewChat, onRemoved }) {
  const { apiFor, refreshCloud } = useConsole()
  const [renaming, setRenaming] = useState(false)
  const renameButton = useRef(null)
  const logText = useRef(null)
  const [log, setLog] = useState(null)
  const [restarting, setRestarting] = useState(null)
  const [error, setError] = useState(null)
  const api = apiFor(here ? null : device.id)
  const status = entry?.status ?? null
  const startedAt = status?.started_at_ms ?? null
  // It has restarted when it says that it started since the press.
  const away = restarting?.state === 'busy'
  useEffect(() => {
    if (away && startedAt !== null && startedAt !== restarting.from) {
      setRestarting({ state: 'done' })
      refreshCloud()
    }
  }, [away, startedAt, restarting?.from, refreshCloud])
  useEffect(() => {
    if (!away) return undefined
    const asks = setInterval(() => refresh(device.id), 1500)
    const enough = setTimeout(() => {
      setRestarting(null)
      setError('It has not come back yet. If it stays away, look at the machine itself.')
    }, RESTART_MS)
    return () => { clearInterval(asks); clearTimeout(enough) }
  }, [away, refresh, device.id])
  const online = here || away || (device.online && device.problem !== 'key_changed')
  const line = away ? { tone: 'quiet', text: 'Restarting RMA', kind: 'updating' } : machineLine({ device, entry, chats, here, kept })
  const risks = riskLines(status)
  const canRestart = online && !here && status?.updates === 'here'
  const release = status?.release ?? (entry?.state === 'old' ? null : device.app_version)
  const facts = [status?.system_name ?? systemName(device.platform), status?.arch, release && release !== 'web' ? `RMA ${release}` : null].filter(Boolean)

  const readTheLog = async () => {
    setError(null)
    setLog({ text: null })
    try {
      const answer = await readLog(api)
      setLog({ text: answer?.text?.trim() || 'The log is empty.' })
    } catch (err) {
      setLog(null)
      setError(errorCopy(err))
    }
  }
  // From the top of the page the log is far below, so the page goes there.
  const goToLog = async () => {
    if (!log) await readTheLog()
    requestAnimationFrame(() => {
      logText.current?.focus({ preventScroll: true })
      logText.current?.scrollIntoView({ block: 'center' })
    })
  }
  const restart = async () => {
    setRestarting({ state: 'busy', from: startedAt })
    setError(null)
    try {
      await restartMachine(api)
    } catch (err) {
      setError(errorCopy(err))
      setRestarting(null)
    }
  }

  const Title = embedded ? 'h3' : 'h1'
  return (
    <>
      <header className="mc-page-head">
        {back}
        {renaming
          ? <Rename name={machineName(device)} onDone={() => { flushSync(() => setRenaming(false)); renameButton.current?.focus({ preventScroll: true }) }} onSave={async (name) => { await renameMachine(api, name); await refreshCloud() }} />
          : <Title ref={headingRef} tabIndex={-1} data-focus-home="" className="mc-title pv">{machineName(device)}</Title>}
        {!renaming && online && onNewChat && (here || device.kind === 'machine') && (
          <button type="button" className="mc-main" onClick={() => onNewChat(here ? null : device.id)}>New chat</button>
        )}
      </header>
      <div className="mc-state">
        <p className="mc-says" data-tone={line.tone} role="status">{line.text}</p>
        {!away && <UpdateAction device={device} entry={entry} chats={chats} refresh={refresh} said={line.kind} onLog={goToLog} />}
        <p className="mc-facts">{facts.join(' · ')}{here ? ' · This computer' : ''}</p>
      </div>

      {line.kind === 'key' && <p className="mc-help">Remove it, then add it again. If you did not reinstall it, find out why its key changed first.</p>}
      {line.kind === 'offline' && (
        <div className="mc-help">
          <p>{offlineHelp(device.platform)}</p>
          {device.platform === 'linux' && <CommandText command={LINUX_RESTART} />}
        </div>
      )}
      {(entry?.state === 'old' || (status?.updates === 'hand' && status.latest)) && (here
        ? <p className="mc-help">Restart RMA on this computer to see its updates and disk here.</p>
        : <div className="mc-help">
            <p>Its RMA is too old to be updated from here. Run this on it once. After that, updates are one press.</p>
            <CommandText command={handUpdate(device.platform)} />
          </div>)}
      {entry?.state === 'failed' && !status && online && <p className="mc-help">It is online but did not answer. <button type="button" className="mc-do" onClick={() => refresh(device.id)}>Ask again</button></p>}

      {here && !web && <Part title="Other devices"><KeepAvailable device={device} kept={kept} onKeep={onKeep} /></Part>}
      {chats.length > 0 && online && (
        <Part title="Working now">
          <ul className="mc-lines">
            {chats.map(({ session, attention }) => (
              <li key={session.id}>
                <button type="button" className="mc-line mc-open" onClick={() => onOpenChat?.(session.id)}>
                  <span className="mc-line-name pv">{chatTitle(session)}</span>
                  <span className="mc-line-note" data-tone={attention ? 'attention' : undefined}>{attention ? 'Needs you' : 'Working'}</span>
                </button>
              </li>
            ))}
          </ul>
        </Part>
      )}
      {status?.disk?.total > 0 && online && (
        <Part title="Disk"><p data-tone={diskLow(status.disk) ? 'bad' : undefined}>{size(status.disk.free)} free of {size(status.disk.total)}</p></Part>
      )}
      {risks.length > 0 && online && (
        <Part title="Staying online">{risks.map((words) => <p key={words}>{words}</p>)}</Part>
      )}
      {(here || device.kind === 'machine') && device.problem !== 'key_changed' && (
        <Part title="Apps"><MachineApps device={device} online={online} manage web={web} /></Part>
      )}
      {onPickMachine && device.kind === 'machine' && device.id !== activeMachineId && (
        <Part title="This workspace">
          <p>It shows the projects and Apps of one machine, and starts new chats there.</p>
          <button type="button" className="mc-do" disabled={!online} onClick={() => onPickMachine(device.id)}>Use this machine</button>
        </Part>
      )}
      <Part title="More">
        <div className="mc-actions">
          {status && online && <button ref={renameButton} type="button" className="mc-do is-quiet" onClick={() => setRenaming(true)}>Rename</button>}
          {canRestart && (restarting?.state === 'ask' ? (
            <span className="mc-choice" role="group" aria-label="Restart RMA" onKeyDown={onEscape(() => setRestarting(null))}>
              <button type="button" className="mc-do is-quiet" autoFocus onClick={() => setRestarting(null)}>Keep running</button>
              <button type="button" className="mc-do is-quiet" onClick={restart}>Restart, stops {chats.length} {chats.length === 1 ? 'chat' : 'chats'}</button>
            </span>
          ) : (
            <button type="button" className="mc-do is-quiet" disabled={away} onClick={() => (chats.length ? setRestarting({ state: 'ask' }) : restart())}>
              {away ? 'Restarting RMA' : 'Restart RMA'}
            </button>
          ))}
          {canRestart && <button type="button" className="mc-do is-quiet" aria-expanded={Boolean(log)} onClick={() => (log ? setLog(null) : readTheLog())}>{log ? 'Hide log' : 'Log'}</button>}
          <DeviceActions device={device} className="mc-do is-quiet" onRemoved={onRemoved} />
        </div>
        {error && <p className="mc-problem" role="alert">{error}</p>}
        <p className="mc-done" role="status">{restarting?.state === 'done' && 'RMA restarted'}</p>
        {log && (log.text == null ? <p className="mc-quiet mc-late">Reading the log</p> : <pre ref={logText} className="mc-log" tabIndex={0} aria-label="Log">{log.text}</pre>)}
      </Part>
    </>
  )
}

export default function MachinePage({ onBack, ...props }) {
  const headingRef = useRef(null)
  useEffect(() => { headingRef.current?.focus({ preventScroll: true }) }, [])
  return (
    <Body
      {...props}
      headingRef={headingRef}
      onRemoved={onBack}
      back={<button type="button" className="mc-back" onClick={onBack}><CaretLeft size={14} aria-hidden="true" />Machines</button>}
    />
  )
}

/** On a phone it is a page over the list, so a swipe or Back closes it. */
export function PhoneMachinePage({ onBack, ...props }) {
  const panelRef = useRef(null)
  useBack(true, onBack)
  useDialog(panelRef, onBack)
  return (
    <div className="dv-modal-backdrop">
      <div className="dv-modal dv-devmodal mc-phone-page" ref={panelRef} tabIndex={-1} role="dialog" aria-modal="true" aria-label={machineName(props.device)}>
        <Body
          {...props}
          onRemoved={onBack}
          back={<button type="button" className="dv-modal-close screen-back" onClick={onBack} aria-label="Back"><CaretLeft aria-hidden="true" /></button>}
        />
      </div>
    </div>
  )
}
