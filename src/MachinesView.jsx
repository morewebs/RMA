// Machines: every computer that runs the account's chats, each with the one
// thing about it that matters now, and under them the devices that only use
// them. A machine opens as a page of its own.

import { useEffect, useMemo, useRef, useState } from 'react'
import { CaretRight, Plus } from '@phosphor-icons/react'
import AddMachineModal from './AddMachineModal.jsx'
import MachineModal from './MachineModal.jsx'
import { isPhone, platformLabel, selfLabel } from './cloud.js'
import MachinePage, { KeepAvailable, PhoneMachinePage } from './features/machines/MachinePage.jsx'
import { RunLine } from './features/machines/SetupHosts.jsx'
import { UpdateAll } from './features/machines/UpdateAction.jsx'
import { chatsOn, isBrowser, machineLine, machineName, sinceWords, splitDevices, systemName } from './features/machines/machine-line.js'
import { useKeptFocus } from './features/machines/keep-focus.js'
import { canKeep, useKept } from './features/machines/this-computer.js'
import { useMachines } from './features/machines/use-machines.js'
import { canSetUp, useSetup } from './features/machines/use-setup.js'
import { joinedLine, useJoined } from './new-devices.js'
import { usePhoneLayout } from './phone-layout.js'
import { PhoneAction } from './phone/PhoneHeader.jsx'
import { usePrivacyMode } from './privacy.js'
import { list as asList, text } from './shape.js'
import { useConsole } from './state/console.jsx'
import './devices.css'
import './features/machines/machines.css'

function MachineRow({ row, isNew, here, active, kept, onKeep, onKept, onOpen, privacy, web }) {
  const { device, entry, chats } = row
  const name = machineName(device)
  const line = machineLine({ device, entry, chats, here, kept })
  return (
    <li className="machines-item" data-away={line.kind === 'offline' ? '' : undefined}>
      <button type="button" className="machines-row" data-machine={device.id} title={privacy ? undefined : name} onClick={onOpen}>
        <span className="machines-name"><span className="pv">{name}</span></span>
        <span className="machines-system">{here ? 'This computer' : systemName(device.platform)}{active ? ', in use' : isNew ? ', new' : ''}</span>
        <span className="machines-line" data-tone={line.tone}>{line.text}</span>
        <CaretRight className="machines-chevron" size={14} aria-hidden="true" />
      </button>
      {here && !web && <KeepAvailable device={device} kept={kept} onKeep={onKeep} onKept={onKept} quiet />}
    </li>
  )
}

function otherLine(device, thisDevice, web) {
  if (device.problem === 'key_changed') return 'Its key changed, so nothing connects to it'
  if (device.id === thisDevice) return web ? 'This browser' : selfLabel(device)
  if (device.online) return 'Online'
  return device.last_seen_at ? `Last seen ${sinceWords(device.last_seen_at)}` : 'Offline'
}

export default function MachinesView({ openDevice = null, web = false, activeMachineId = null, onPickMachine = null, onOpenChat = null, onNewChat = null, embedded = false }) {
  const privacy = usePrivacyMode()
  const phone = usePhoneLayout()
  const { devices, devicesAnswered, thisDevice, cloud, connection, sessions, chats, refreshCloud, setDeviceKind } = useConsole()
  const [adding, setAdding] = useState(false)
  const [openId, setOpenId] = useState(null)
  const [everyBrowser, setEveryBrowser] = useState(false)
  const [asking, setAsking] = useState(false)
  const [kept, keep] = useKept()
  const [justKept, setJustKept] = useState(null)
  const setup = useSetup(canSetUp({ web }))
  // The command palette's machine row lands here with that machine open.
  useEffect(() => {
    if (openDevice) setOpenId(openDevice.id)
  }, [openDevice?.nonce])

  // What joined since the last look comes first, and keeps its place and its
  // word for this visit. There is nothing to confirm.
  const joined = useJoined({ cloud, devices, thisDevice })
  // The account view names this computer even before the device list has
  // answered. Unknown is not empty.
  const { machines, others } = useMemo(() => {
    const rows = asList(devices)
    const me = cloud?.device
    return splitDevices(me?.id && !rows.some((device) => device.id === me.id) ? [me, ...rows] : rows, thisDevice ?? me?.id, { joined, here: !web })
  }, [devices, cloud?.device, thisDevice, joined, web])
  const { entries, refresh } = useMachines(machines)
  const rows = machines.map((device) => ({ device, entry: entries[device.id] ?? null, chats: chatsOn(sessions, chats, device.id, thisDevice) }))
  const newCount = asList(devices).filter((device) => joined.has(device.id)).length
  const open = rows.find((row) => row.device.id === openId) ?? null
  const openOther = open ? null : others.find((device) => device.id === openId) ?? null
  // A machine that joined is in the list itself.
  const runs = setup.runs.filter((run) => !(['ready', 'joining'].includes(run.state) && machines.some((device) => device.id === run.device_id)))

  // Browsers pile up. The old ones wait behind one press, unless one is news.
  const old = others.filter((device) => isBrowser(device) && !device.online && !device.problem && !joined.has(device.id) && device.id !== thisDevice)
  const folded = !everyBrowser && old.length > 2 ? old : []
  const stalled = !devicesAnswered && ['error', 'disconnected'].includes(connection?.state)

  // Back lands on the row that was opened, where the list was left.
  const view = useRef(null)
  useKeptFocus(view)
  // In Settings, the settings panel is what scrolls.
  const scroller = () => (embedded ? view.current?.closest('.wst-content') : view.current)
  const left = useRef(null)
  const openMachine = (id) => {
    left.current = { id, top: scroller()?.scrollTop ?? 0 }
    setOpenId(id)
  }
  const inline = Boolean(open) && !phone
  useEffect(() => {
    const box = scroller()
    if (!box) return
    if (inline) { box.scrollTop = 0; return }
    if (!left.current || phone) return
    const { id, top } = left.current
    left.current = null
    box.scrollTop = top
    view.current.querySelector(`[data-machine="${CSS.escape(id)}"]`)?.focus({ preventScroll: true })
  }, [inline, phone])

  const me = thisDevice ?? cloud?.device?.id
  const here = (device) => !web && device.id === me
  const page = open && {
    ...open, here: here(open.device), kept, onKeep: keep, refresh, web, embedded, activeMachineId, onPickMachine, onOpenChat, onNewChat,
    onBack: () => setOpenId(null),
  }

  const undoKeep = async () => {
    const { device, wasMachine } = justKept
    setJustKept(null)
    try {
      if (canKeep) await keep(false)
      if (!wasMachine) await setDeviceKind(device.id, 'desktop')
    } catch {
      /* its row says what holds */
    }
  }

  const Title = embedded ? 'h3' : 'h1'
  const Section = embedded ? 'h3' : 'h2'
  return (
    <div
      className="machines"
      data-embedded={embedded || undefined}
      ref={view}
      onKeyDown={(event) => { if (inline && event.key === 'Escape' && !event.defaultPrevented && !event.target.closest('[role="dialog"]')) { event.preventDefault(); setOpenId(null) } }}
    >
      <div className="machines-content">
        <PhoneAction icon={Plus} label="Add a machine" aria-haspopup="dialog" onClick={() => setAdding(true)} />
        {inline ? <MachinePage key={open.device.id} {...page} /> : <>
          <header className="machines-head" data-page-head="">
            <Title className="mc-title" tabIndex={-1} data-focus-home="">Machines</Title>
            <button type="button" className="mc-main" aria-haspopup="dialog" onClick={() => setAdding(true)}>Add a machine</button>
          </header>
          <UpdateAll rows={rows} refresh={refresh}>
            {stalled ? (
              <span role="alert">Your devices could not be read. <button type="button" className="mc-do" disabled={asking} onClick={async () => {
                setAsking(true)
                try { await refreshCloud() } catch { /* the line stays */ } finally { setAsking(false) }
              }}>Try again</button></span>
            ) : !devicesAnswered && <span className="mc-late" role="status">Checking your devices…</span>}
          </UpdateAll>
          {justKept && <p className="machines-note" role="status" data-arrives="">
            {canKeep
              ? `${justKept.wasMachine ? '' : 'Your other devices can run chats here now. '}RMA starts when you sign in to this computer and stays in the tray when you close its window.`
              : 'Your other devices can run chats here now.'}{' '}
            <button type="button" className="mc-do" onClick={undoKeep}>Undo</button>
          </p>}
          {newCount > 0 && <p className="machines-note">{joinedLine(newCount)}</p>}
          <section className="machines-directory" aria-label="Machines">
            <ul className="machines-list">
              {rows.map((row) => (
                <MachineRow
                  key={row.device.id}
                  row={row}
                  isNew={joined.has(row.device.id)}
                  here={here(row.device)}
                  active={Boolean(activeMachineId && row.device.id === activeMachineId)}
                  kept={kept}
                  onKeep={keep}
                  onKept={setJustKept}
                  web={web}
                  privacy={privacy}
                  onOpen={() => openMachine(row.device.id)}
                />
              ))}
              {runs.map((run) => <li key={run.id} className="machines-run"><RunLine run={run} onAct={setup.act} onPaste={() => setAdding(true)} /></li>)}
            </ul>
            {devicesAnswered && runs.length === 0 && !rows.some((row) => !here(row.device)) && (
              <p className="machines-note">Add a server or another computer to run chats there and follow them from here and your phone.</p>
            )}
          </section>
          {others.length > 0 && (
            <section className="machines-others" aria-labelledby="machines-others-title">
              <Section id="machines-others-title">Other devices</Section>
              <ul className="machines-list">
                {others.filter((device) => !folded.includes(device)).map((device) => (
                  <li className="machines-item" key={device.id}>
                    <button type="button" className="machines-row" aria-haspopup="dialog" title={privacy ? undefined : text(device.name)} onClick={() => setOpenId(device.id)}>
                      <span className="machines-name"><span className="pv">{text(device.name) || 'Unnamed device'}</span></span>
                      <span className="machines-system">{isBrowser(device) || (web && device.id === me) ? 'Browser' : isPhone(device) ? platformLabel(text(device.platform)) : systemName(device.platform)}{joined.has(device.id) ? ', new' : ''}</span>
                      <span className="machines-line" data-tone={device.problem === 'key_changed' ? 'bad' : device.online ? 'quiet' : 'away'}>{otherLine(device, me, web)}</span>
                      <CaretRight className="machines-chevron" size={14} aria-hidden="true" />
                    </button>
                  </li>
                ))}
              </ul>
              {folded.length > 0 && <button type="button" className="mc-do is-quiet" onClick={() => setEveryBrowser(true)}>Show {folded.length} older browsers</button>}
            </section>
          )}
        </>}
      </div>
      {open && phone && <PhoneMachinePage key={open.device.id} {...page} />}
      {adding && <AddMachineModal web={web} onNewChat={onNewChat} onClose={() => setAdding(false)} />}
      {openOther && (
        <MachineModal device={openOther} web={web} activeMachineId={activeMachineId} onPickMachine={onPickMachine} onClose={() => setOpenId(null)} />
      )}
    </div>
  )
}
