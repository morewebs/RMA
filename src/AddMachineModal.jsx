// Adding a machine: this computer installs RMA over SSH, or one command does it
// on the machine itself. One window from the first press to the first chat.

import { useId, useMemo, useRef, useState } from 'react'
import { CaretLeft, X } from '@phosphor-icons/react'
import { useDialog } from './dialog-focus.js'
import { errorCopy } from './error-copy.js'
import MachineApps from './features/machines/MachineApps.jsx'
import PasteCommand from './features/machines/PasteCommand.jsx'
import { AddressField, HostList, RunList, lastApps } from './features/machines/SetupHosts.jsx'
import { machineName } from './features/machines/machine-line.js'
import { canSetUp, isMoving, useSetup } from './features/machines/use-setup.js'
import { useConsole } from './state/console.jsx'
import { useBack } from './use-back.js'
import './devices.css'
import './features/machines/machines.css'

const DOWNLOAD = 'https://rma.sh/#download'

export default function AddMachineModal({ onClose, web = false, onNewChat = null }) {
  const panelRef = useRef(null)
  const titleId = useId()
  useBack(true, onClose)
  const { devices } = useConsole()
  const ssh = canSetUp({ web })
  const setup = useSetup(ssh)
  const [step, setStep] = useState(null)
  const [hosts, setHosts] = useState([])
  const [reading, setReading] = useState(false)
  const [problem, setProblem] = useState(null)
  const [ticked, setTicked] = useState(() => new Set())
  const [joinedId, setJoinedId] = useState(null)

  // Work that is still going is what somebody comes back for.
  const at = step ?? (setup.runs.some((run) => run.state !== 'ready') ? 'runs' : 'start')
  const go = (next) => {
    setStep(next)
    panelRef.current?.focus({ preventScroll: true })
  }
  useDialog(panelRef, () => (at === 'hosts' ? go('start') : onClose()))

  const showHosts = async () => {
    go('hosts')
    setReading(true)
    setProblem(null)
    try {
      const found = (await setup.hosts())?.hosts ?? []
      setHosts((typed) => [...typed.filter((host) => !found.some((one) => one.name === host.name)), ...found])
    } catch (err) {
      setProblem(errorCopy(err))
    } finally {
      setReading(false)
    }
  }
  const addAddress = (address) => {
    setHosts((before) => (before.some((host) => host.name === address) ? before : [{ name: address, address }, ...before]))
    setTicked((before) => new Set([...before, address]))
    if (at !== 'hosts') go('hosts')
  }
  const tick = (name) => setTicked((before) => {
    const next = new Set(before)
    if (!next.delete(name)) next.add(name)
    return next
  })

  const added = useMemo(() => new Set([
    ...(devices ?? []).filter((device) => device.kind === 'machine').map((device) => machineName(device).toLowerCase()),
    ...setup.runs.filter((run) => (devices ?? []).some((device) => device.id === run.device_id)).map((run) => run.host.toLowerCase()),
  ]), [devices, setup.runs])

  const joined = (devices ?? []).find((device) => device.id === joinedId) ?? null
  const ready = setup.runs.filter((run) => run.state === 'ready')
  const moving = setup.runs.some(isMoving)
  const first = at === 'joined' ? (joined?.online ? joined.id : null) : ready[0]?.device_id
  const chat = (id) => () => { onNewChat(id); onClose() }
  const title = at === 'joined' && joined
    ? joined.online ? `${machineName(joined)} is ready` : `${machineName(joined)} joined`
    : at === 'runs' && !moving && ready.length === 1 && setup.runs.length === 1 ? `${ready[0].host} is ready`
      : at === 'hosts' ? 'Choose machines' : 'Add a machine'

  return (
    <div className="dv-modal-backdrop mc-dialog-backdrop" onMouseDown={(event) => { if (event.target === event.currentTarget) onClose() }}>
      <div className="dv-modal enroll-machine" ref={panelRef} tabIndex={-1} role="dialog" aria-modal="true" aria-labelledby={titleId}>
        <header className="mc-dialog-head">
          {at === 'hosts' && <button type="button" className="dv-modal-close screen-back" aria-label="Back" onClick={() => go('start')}><CaretLeft aria-hidden="true" /></button>}
          <h2 id={titleId}>{title}</h2>
          <button type="button" className="dv-modal-close" aria-label="Close" onClick={onClose}><X aria-hidden="true" /></button>
        </header>

        {at === 'start' && (
          <div className="mc-dialog-body">
            {ssh && setup.supported !== false && (
              <section className="mc-way">
                <h3>From this computer, over SSH</h3>
                <p>When you press, RMA reads the host names, users and ports in your SSH config. It does not read your keys or save the list.</p>
                <div className="mc-ssh">
                  <button type="button" className="mc-main" onClick={showHosts}>Show my SSH hosts</button>
                  <span>or type an address</span>
                  <AddressField onAdd={addAddress} />
                </div>
              </section>
            )}
            <section className="mc-way">
              <h3>On the machine itself</h3>
              <p>One command installs RMA there and adds it to your account.</p>
              <PasteCommand onJoined={(id) => { setJoinedId(id); go('joined') }} />
            </section>
            <p className="mc-quiet">On a computer you sit at, <a href={DOWNLOAD} target="_blank" rel="noreferrer">install the RMA app</a> and sign in instead.</p>
          </div>
        )}

        {at === 'hosts' && (
          <HostList
            hosts={hosts}
            added={added}
            reading={reading}
            problem={problem}
            ticked={ticked}
            onTick={tick}
            onAdd={addAddress}
            onInstall={async (names, apps) => {
              await setup.start(names, apps)
              setTicked(new Set())
              go('runs')
            }}
          />
        )}

        {at === 'runs' && <>
          <div className="mc-dialog-body">
            <RunList runs={setup.runs} onAct={setup.act} />
            {setup.runs.length === 0 && <p className="mc-quiet">Nothing is being installed.</p>}
          </div>
          <footer className="mc-dialog-foot">
            <p>{moving && 'You can close this. It goes on, and Machines shows it.'}</p>
            <button type="button" className="mc-do" onClick={() => go('start')}>Add another</button>
            {first && onNewChat
              ? <button type="button" className="mc-main" onClick={chat(first)}>New chat on {ready[0].host}</button>
              : <button type="button" className="mc-do" onClick={onClose}>Close</button>}
          </footer>
        </>}

        {at === 'joined' && joined && <>
          <div className="mc-dialog-body">
            {joined.online
              ? <><p>Install and sign in to the Apps you want on it.</p><MachineApps device={joined} wanted={lastApps() ?? ['claude', 'codex']} manage web={web} /></>
              : <p role="status">It has your account now. Waiting for it to come online.</p>}
          </div>
          <footer className="mc-dialog-foot">
            <button type="button" className="mc-do" onClick={() => { setJoinedId(null); go('start') }}>Add another</button>
            {first && onNewChat
              ? <button type="button" className="mc-main" onClick={chat(first)}>New chat</button>
              : <button type="button" className="mc-do" onClick={onClose}>Close</button>}
          </footer>
        </>}
      </div>
    </div>
  )
}
