// One machine: what it does now, what it has, and what can be done with it.
// The same page on a wide window and on a phone, where it slides in over the list.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { flushSync } from 'react-dom'
import { ArrowsClockwise, Broadcast, CaretLeft, DotsThree, FileText, PencilSimple, SquaresFour, Trash } from '@phosphor-icons/react'
import DeviceActions, { changesKind } from '../DeviceActions.jsx'
import PickerMenu from '../PickerMenu.jsx'
import { HarnessMark } from '../brand-marks.jsx'
import { useDialog } from '../dialog-focus.js'
import { isPhone, platformLabel } from '../cloud.js'
import { errorCopy } from '../error-copy.js'
import { harnessName } from '../harness-names.js'
import { chatTitle } from '../shape.js'
import { openFiles } from '../features/files/open-files.js'
import { openTerminal } from '../features/terminal/open-terminal.js'
import { useConsole } from '../state/console.jsx'
import { useBack } from '../use-back.js'
import Ask from './Ask.jsx'
import CommandText from './CommandText.jsx'
import MachineAccounts from './MachineAccounts.jsx'
import MachineSites from './MachineSites.jsx'
import { Part, Row, SystemMark } from './parts.jsx'
import { onEscape, useKeptFocus } from './keep-focus.js'
import { UpdateRow } from './UpdateAction.jsx'
import { LINUX_RESTART, diskLow, endsWords, handUpdate, machineLine, machineName, isBrowser, offlineHelp, riskLines, size, systemName } from './machine-line.js'
import { canKeep } from './this-computer.js'
import { readLog, renameMachine, restartMachine } from './use-machines.js'

const RESTART_MS = 60_000

/** Whether other devices may start chats on this computer, and whether RMA stays on for them. */
function KeepAvailable({ device, kept, onKeep }) {
  const { setDeviceKind } = useConsole()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState(null)
  const machine = device.kind === 'machine'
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
  const stop = run(async () => {
    await setDeviceKind(device.id, 'desktop')
    if (kept) await onKeep(false)
  })
  const keep = run(async () => {
    if (!machine) await setDeviceKind(device.id, 'machine')
    if (canKeep && !(await onKeep(true))) setError('This computer did not let RMA start by itself. It is available while RMA is open.')
  })
  return (
    <Row
      mark={<Broadcast size={20} />}
      name={machine ? 'Used by your other devices' : 'Use it from your other devices'}
      tone={error ? 'bad' : undefined}
      meta={error ? <span role="alert">{error}</span>
        : !machine ? (canKeep ? 'They can run chats here. RMA then starts when you sign in, and stays on when you close its window.' : 'They can run chats here.')
          : kept ? 'Whenever this computer is on and you are signed in to it' : 'While RMA is open'}
    >
      {machine && <button type="button" className="dv-act" disabled={busy} onClick={stop}>Stop letting them</button>}
      {machine && kept && <button type="button" className="dv-act" disabled={busy} onClick={run(() => onKeep(false))}>Only while RMA is open</button>}
      {(!machine || kept === false) && <button type="button" className="dv-act" disabled={busy} onClick={keep}>{canKeep ? 'Keep it available' : 'Let other devices use it'}</button>}
    </Row>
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
      <button type="submit" className="dv-act dv-apps-primary" disabled={busy}>Save</button>
      <button type="button" className="dv-act" onClick={onDone}>Cancel</button>
      {error && <p className="mc-problem" role="alert">{error}</p>}
    </form>
  )
}

function Body({ device, entry, chats, says = null, addFirst = false, here, kept, onKeep, refresh, web, embedded, phone = false, back, headingRef, activeMachineId, onPickMachine, onOpenChat, onNewChat, onRemoved }) {
  const { apiFor, refreshCloud, thisDevice } = useConsole()
  const [menu, setMenu] = useState(false)
  const closeMenu = useCallback(() => setMenu(false), [])
  const [asked, setAsked] = useState(null)
  const [settled, setSettled] = useState(false)
  const appsSettled = useCallback(() => setSettled(true), [])
  const [renaming, setRenaming] = useState(false)
  const menuButton = useRef(null)
  const logText = useRef(null)
  const [log, setLog] = useState(null)
  const [restarting, setRestarting] = useState(null)
  const [error, setError] = useState(null)
  const api = useMemo(() => apiFor(here ? null : device.id), [apiFor, here, device.id])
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
  const line = away ? { tone: 'quiet', text: 'Restarting RMA', kind: 'updating' } : says ?? machineLine({ device, entry, chats, here, kept })
  const risks = riskLines(status)
  const ends = endsWords(chats.length, status?.terminals)
  const canRestart = online && !here && status?.updates === 'here'
  const release = status?.release ?? (entry?.state === 'old' ? null : device.app_version)
  const facts = [status?.system_name ?? (isBrowser(device) ? 'Browser' : isPhone(device) ? platformLabel(device.platform) : systemName(device.platform)), release && release !== 'web' ? `RMA ${release}` : null].filter(Boolean)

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
      if (logText.current) logText.current.scrollTop = logText.current.scrollHeight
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

  const lost = device.problem === 'key_changed'
  const hasApps = (here || device.kind === 'machine') && !lost
  // What it says about itself stands over its chats and Apps, so they wait for it.
  const known = !online || Boolean(says || entry)
  const full = online && diskLow(status?.disk)
  const canChat = onNewChat && !lost && (here || device.kind === 'machine')
  const actions = [
    ...(status && online ? [{ id: 'rename', name: 'Rename', icon: PencilSimple }] : []),
    ...(canRestart ? [
      { id: 'restart', name: 'Restart RMA', icon: ArrowsClockwise, disabled: away },
      { id: 'log', name: log ? 'Hide log' : 'Show log', icon: FileText },
    ] : []),
    ...(!says && changesKind(device, thisDevice) ? [{ id: 'kind', name: device.kind === 'machine' ? 'Stop running chats…' : 'Make it a machine…', icon: Broadcast }] : []),
    ...(says ? [] : [{ id: 'remove', name: 'Remove…', icon: Trash, tone: 'danger' }]),
  ]
  const choose = (id) => {
    // The menu gives the keyboard back as it goes, so what is chosen comes
    // after it. One thing is asked at a time.
    flushSync(closeMenu)
    setAsked(null)
    setRestarting((now) => (now?.state === 'ask' ? null : now))
    if (id === 'rename') setRenaming(true)
    else if (id === 'restart') { if (ends) setRestarting({ state: 'ask' }); else restart() }
    else if (id === 'log') { if (log) setLog(null); else goToLog() }
    else setAsked(id)
  }
  const leave = (close) => () => { flushSync(close); menuButton.current?.focus({ preventScroll: true }) }

  const Title = embedded ? 'h3' : 'h1'
  const more = !renaming && actions.length > 0 && (
    <span className="mc-menu">
      <button ref={menuButton} type="button" className="dv-apps-icon-button" aria-label={`Actions for ${machineName(device)}`} title="Machine actions"
        aria-haspopup="menu" aria-expanded={menu} data-picker="machine-actions" onClick={() => setMenu((now) => !now)}>
        <DotsThree size={20} weight="bold" />
      </button>
      {menu && <PickerMenu label="Machine actions" presentation="actions" hideSearch items={actions} renderIcon={({ icon: Icon }) => <Icon size={16} />} onChoose={choose} onClose={closeMenu} />}
    </span>
  )
  const start = !renaming && canChat && <>
    <button type="button" className={addFirst ? 'dv-act' : 'mc-main'} disabled={!online} onClick={() => onNewChat(here ? null : device.id)}>New chat</button>
    <button type="button" className="dv-act" disabled={!online} onClick={() => openFiles({ machine: here ? null : device.id })}>Files</button>
    <button type="button" className="dv-act" disabled={!online} onClick={() => openTerminal({ machine: here ? null : device.id })}>Terminal</button>
  </>
  const disk = status?.disk?.total > 0 && (
    <Part title="Disk">
      <div className="mc-disk" data-low={full || undefined}>
        <span className="usage-bar" aria-hidden="true"><span style={{ width: `${Math.round((status.disk.free / status.disk.total) * 100)}%` }} /></span>
        <b>{size(status.disk.free)} free</b>
        <span>of {size(status.disk.total)}</span>
      </div>
    </Part>
  )
  return (
    <>
      <header className="mc-page-head">
        {back}
        {!phone && <span className="mc-mark"><SystemMark device={device} size={40} /></span>}
        <div className="mc-who">
          {renaming
            ? <Rename name={machineName(device)} onDone={leave(() => setRenaming(false))} onSave={async (name) => { await renameMachine(api, name); await refreshCloud() }} />
            : <Title ref={headingRef} tabIndex={-1} data-focus-home="" className="mc-title pv">{machineName(device)}</Title>}
          {!phone && <>
            <p className="mc-says" data-tone={line.tone} role="status">{line.text}</p>
            <p className="mc-facts">{here ? 'This computer · ' : ''}{facts.join(' · ')}</p>
          </>}
        </div>
        {!phone && start}
        {more}
      </header>
      {phone && <>
        <p className="mc-says" data-tone={line.tone} role="status">{line.text}</p>
        <p className="mc-facts">{here ? 'This computer · ' : ''}{facts.join(' · ')}</p>
        {start && <div className="mc-start">{start}</div>}
      </>}

      {line.kind === 'key' && (
        <div className="mc-help">
          <p>Remove it, then add it again. If you did not reinstall it, find out why its key changed first.</p>
          <button type="button" className="dv-act" onClick={() => setAsked('remove')}>Remove…</button>
        </div>
      )}
      {full && <p className="mc-help">Chats fail when it is full. Delete what you no longer need on it, or ask a chat there to find what takes the room.</p>}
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
      {entry?.state === 'failed' && !status && online && <div className="mc-help"><p>It is online but did not answer.</p><button type="button" className="dv-act" onClick={() => refresh(device.id)}>Ask again</button></div>}

      <div className="mc-first">
        {error && <p className="mc-problem" role="alert">{error}</p>}
        <p className="mc-done" role="status">{restarting?.state === 'done' && 'RMA restarted'}</p>
        {!away && <UpdateRow device={device} entry={entry} chats={chats} refresh={refresh} onLog={goToLog} />}
        {says && changesKind(device, thisDevice) && (
          <Row mark={<Broadcast size={20} />} name="Use it from your other devices" meta="They can run chats on it">
            <button type="button" className="dv-act" onClick={() => setAsked('kind')}>Make it a machine…</button>
          </Row>
        )}
        {says && !lost && (
          <Row mark={<Trash size={20} />} name="Remove from your account" meta="It can no longer reach your Cloud chats">
            <button type="button" className="dv-act" onClick={() => setAsked('remove')}>Remove…</button>
          </Row>
        )}
        {here && !web && <KeepAvailable device={device} kept={kept} onKeep={onKeep} />}
        {onPickMachine && !lost && device.kind === 'machine' && device.id !== activeMachineId && (
          <Row mark={<SquaresFour size={20} />} name="Use it for this workspace" meta="Shows its projects and Apps, and starts new chats on it">
            <button type="button" className="dv-act" disabled={!online} onClick={() => onPickMachine(device.id)}>Use it</button>
          </Row>
        )}
      </div>

      {known && chats.length > 0 && online && (
        <Part title="Working now">
          {chats.map(({ session, attention }) => (
            <Row key={session.id} mark={<HarnessMark harness={session.harness} size={18} />} name={<span className="pv">{chatTitle(session)}</span>}
              tone={attention ? 'attention' : undefined} meta={`${harnessName(session.harness)} · ${attention ? 'Needs you' : 'Working'}`}
              action="Open" onOpen={() => onOpenChat?.(session.id)} />
          ))}
        </Part>
      )}
      {full && known && disk}
      {known && hasApps && <MachineAccounts device={device} online={online} web={web} here={here} phone={phone} onSettled={appsSettled} />}
      {/* Under the Apps, so it waits for them and nothing below them moves. */}
      {online && known && (settled || !hasApps) && <>
        {!full && disk}
        {risks.length > 0 && <Part title="Staying online">{risks.map((words) => <p key={words}>{words}</p>)}</Part>}
        {hasApps && <MachineSites key={device.id} api={api} machine={here ? null : device.id} name={machineName(device)} />}
      </>}
      {log && (
        <Part title="Log">
          {log.text == null ? <p className="mc-quiet mc-late">Reading the log</p> : <pre ref={logText} className="mc-log" tabIndex={0} aria-label="Log">{log.text}</pre>}
        </Part>
      )}
      {asked && (
        <Ask onClose={leave(() => setAsked(null))}
          title={asked === 'kind' ? (device.kind === 'machine' ? 'Stop running chats' : 'Make it a machine') : here ? 'Leave Cloud' : 'Remove from your account'}>
          {asked === 'kind' && <p className="dv-actions-note">{device.kind === 'machine'
            ? <>Your other devices can no longer run chats on <span className="pv">{machineName(device)}</span>.</>
            : <>Your other devices can then run chats on <span className="pv">{machineName(device)}</span>.</>}</p>}
          <DeviceActions device={device} only={asked} onClose={leave(() => setAsked(null))} onRemoved={onRemoved} />
        </Ask>
      )}
      {restarting?.state === 'ask' && (
        <Ask title="Restart RMA" onClose={leave(() => setRestarting(null))}>
          <p className="dv-actions-note">This stops {ends ?? 'nothing'} on <span className="pv">{machineName(device)}</span>.</p>
          <button type="button" className="dv-act" data-dialog-initial="" onClick={leave(() => setRestarting(null))}>Keep running</button>
          <button type="button" className="dv-act" onClick={() => { leave(() => setRestarting(null))(); restart() }}>Restart</button>
        </Ask>
      )}
    </>
  )
}

/** Beside the list it has no way back, and leaves the keyboard in the list. */
export default function MachinePage({ onBack, onRemoved, beside = false, ...props }) {
  const headingRef = useRef(null)
  useEffect(() => { if (!beside) headingRef.current?.focus({ preventScroll: true }) }, [beside])
  return (
    <Body
      {...props}
      headingRef={headingRef}
      onRemoved={onRemoved}
      back={!beside && <button type="button" className="mc-back" onClick={onBack}><CaretLeft size={14} aria-hidden="true" />Machines</button>}
    />
  )
}

/** On a phone it is a page over the list, so a swipe or Back closes it. */
export function PhoneMachinePage({ onBack, onRemoved, ...props }) {
  const panelRef = useRef(null)
  useBack(true, onBack)
  useDialog(panelRef, onBack)
  useKeptFocus(panelRef)
  return (
    <div className="dv-modal-backdrop">
      <div className="dv-modal dv-devmodal mc-phone-page" ref={panelRef} tabIndex={-1} role="dialog" aria-modal="true" aria-label={machineName(props.device)}>
        <Body
          {...props}
          phone
          onRemoved={onRemoved}
          back={<button type="button" className="dv-modal-close screen-back" onClick={onBack} aria-label="Back"><CaretLeft aria-hidden="true" /></button>}
        />
      </div>
    </div>
  )
}
