// Machines: every computer that runs the account's chats, each with the one
// thing about it that matters now, and under them the devices that only use
// them. A wide window shows the chosen one beside the list, others open it as
// a page of its own.

import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { Plus } from '@phosphor-icons/react'
import AddMachineModal from './AddMachineModal.jsx'
import { isPhone, platformLabel, selfLabel } from './cloud.js'
import MachinePage, { PhoneMachinePage } from './machines/MachinePage.jsx'
import { runLine } from './machines/setup-words.js'
import { UpdateAll } from './machines/UpdateAction.jsx'
import { SystemMark } from './machines/parts.jsx'
import { chatsOn, isBrowser, machineLine, machineName, sinceWords, splitDevices, systemName } from './machines/machine-line.js'
import { useKeptFocus } from './machines/keep-focus.js'
import { useKept } from './machines/this-computer.js'
import { useMachines } from './machines/use-machines.js'
import { canSetUp, useSetup } from './machines/use-setup.js'
import { joinedLine, useJoined } from './new-devices.js'
import { usePhoneLayout } from './phone-layout.js'
import { PhoneAction } from './phone/PhoneHeader.jsx'
import { usePrivacyMode } from './privacy.js'
import { list as asList, text } from './shape.js'
import { useConsole } from './state/console.jsx'
import './devices.css'
import './apps-manager.css'
import './app-usage.css'
import './machines/machines.css'

const WIDE = 860
const LAST_KEY = 'openremote-machine-open'

const lastOpened = () => {
  try { return localStorage.getItem(LAST_KEY) } catch { return null }
}

/** Whether a list and a page fit beside each other, measured before the first paint. */
function useWide(ref, possible) {
  const [wide, setWide] = useState(false)
  useLayoutEffect(() => {
    if (!possible) { setWide(false); return undefined }
    const measure = () => setWide(ref.current.clientWidth >= WIDE)
    measure()
    const watcher = new ResizeObserver(measure)
    watcher.observe(ref.current)
    return () => watcher.disconnect()
  }, [ref, possible])
  return wide
}

/** One line of the list: its system, its name, and what matters about it now. */
function ListRow({ mark, name, system = null, word = null, line, current = false, privacy, ...rest }) {
  return (
    <button type="button" className="machines-row" aria-current={current || undefined} title={privacy ? undefined : name} {...rest}>
      <span className="machines-mark">{mark}</span>
      <span className="machines-name pv">{name}</span>
      <span className="machines-line" data-tone={line.tone}>{word ? `${word} · ` : ''}{line.text}</span>
      {system && <span className="mc-sr">{system}</span>}
    </button>
  )
}

/** This computer says that it is this computer, unless something is the matter. */
function rowLine({ device, entry, chats, here, kept }) {
  const line = machineLine({ device, entry, chats, here, kept })
  return here && ['ready', 'alone', 'open-only'].includes(line.kind) ? { tone: 'quiet', text: 'This computer' } : line
}

function otherLine(device, thisDevice, web) {
  if (device.problem === 'key_changed') return { tone: 'bad', kind: 'key', text: 'Its key changed, so nothing connects to it' }
  if (device.id === thisDevice) return { tone: 'quiet', text: web ? 'This browser' : selfLabel(device) }
  if (device.online) return { tone: 'quiet', text: 'Online' }
  return { tone: 'away', text: device.last_seen_at ? `Last seen ${sinceWords(device.last_seen_at)}` : 'Offline' }
}

export default function MachinesView({ openDevice = null, web = false, activeMachineId = null, onPickMachine = null, onOpenChat = null, onNewChat = null, embedded = false }) {
  const privacy = usePrivacyMode()
  const phone = usePhoneLayout()
  const { devices, devicesAnswered, thisDevice, cloud, connection, sessions, chats, refreshCloud } = useConsole()
  const [adding, setAdding] = useState(false)
  const [openId, setOpenId] = useState(null)
  const [everyBrowser, setEveryBrowser] = useState(false)
  const [asking, setAsking] = useState(false)
  const [added, setAdded] = useState([])
  const [kept, keep] = useKept()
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
  // What was added from here is nobody else's.
  const own = new Set([...added, ...setup.runs.map((run) => run.device_id)])
  const newCount = asList(devices).filter((device) => joined.has(device.id) && !own.has(device.id)).length
  // A machine that joined is in the list itself.
  const runs = setup.runs.filter((run) => !(['ready', 'joining'].includes(run.state) && machines.some((device) => device.id === run.device_id)))

  // Browsers pile up. The old ones wait behind one press, unless one is news.
  const old = others.filter((device) => isBrowser(device) && !device.online && !device.problem && !joined.has(device.id) && device.id !== thisDevice)
  const folded = !everyBrowser && old.length > 2 ? old : []
  const stalled = !devicesAnswered && ['error', 'disconnected'].includes(connection?.state)

  const me = thisDevice ?? cloud?.device?.id
  const here = (device) => !web && device.id === me
  const view = useRef(null)
  const wide = useWide(view, !embedded && !phone)
  const find = (id) => rows.find((row) => row.device.id === id) ?? null
  const findOther = (id) => { const device = others.find((other) => other.id === id); return device ? { device, entry: null, chats: [], says: otherLine(device, me, web) } : null }
  // Beside the list there is always one open: the last one looked at, else the
  // first. Until the devices are known it is not replaced by another.
  const [last] = useState(lastOpened)
  const open = find(openId) ?? findOther(openId) ?? (wide ? find(last) ?? (devicesAnswered || stalled ? rows[0] : null) ?? null : null)
  const alone = devicesAnswered && runs.length === 0 && !rows.some((row) => !here(row.device))

  useKeptFocus(view)
  // Back lands on the row that was opened, where the list was left. In
  // Settings, the settings panel is what scrolls.
  const scroller = () => (embedded ? view.current?.closest('.wst-content') : view.current)
  const left = useRef(null)
  const openMachine = (id) => {
    if (!wide) left.current = { id, top: scroller()?.scrollTop ?? 0 }
    setOpenId(id)
    try { localStorage.setItem(LAST_KEY, id) } catch { /* it opens on the first one next time */ }
  }
  const inline = Boolean(open) && !phone && !wide
  useEffect(() => {
    const box = scroller()
    if (!box || wide) return
    if (inline) { box.scrollTop = 0; return }
    if (!left.current || phone) return
    const { id, top } = left.current
    left.current = null
    box.scrollTop = top
    rowAt(id)?.focus({ preventScroll: true })
  }, [inline, phone, wide])

  const rowAt = (id) => view.current?.querySelector(`[data-machine="${CSS.escape(id)}"]`)
  // The next one in the list takes the place of one that was removed.
  const removed = (id) => {
    const ids = [...rows.map((row) => row.device.id), ...others.map((device) => device.id)]
    const at = ids.indexOf(id)
    const next = ids[at + 1] ?? ids[at - 1]
    if (!next) { setOpenId(null); return }
    if (wide) openMachine(next)
    else {
      if (left.current) left.current.id = next
      setOpenId(null)
    }
    taker.current = next
  }
  const taker = useRef(null)
  // Once the page over the list has closed, which gives the focus back itself.
  useEffect(() => {
    const id = taker.current
    if (!id) return
    taker.current = null
    const box = scroller()
    if (phone && box && left.current) box.scrollTop = left.current.top
    rowAt(id)?.focus({ preventScroll: true })
  }, [openId])

  const page = open && {
    ...open, here: here(open.device), kept, onKeep: keep, refresh, web, embedded, activeMachineId, onPickMachine, onOpenChat, onNewChat,
    onBack: () => setOpenId(null),
    onRemoved: () => removed(open.device.id),
  }
  const rowOf = (device) => ({
    'data-machine': device.id, privacy, current: wide && open?.device.id === device.id, onClick: () => openMachine(device.id),
  })

  const Title = embedded ? 'h3' : 'h1'
  const Section = embedded ? 'h3' : 'h2'
  const list = (
    <div className="machines-pane">
      <header className="machines-head" data-page-head="">
        <Title className="mc-title" tabIndex={-1} data-focus-home="">Machines</Title>
        <button type="button" className={wide && !alone ? 'dv-act' : 'mc-main'} aria-haspopup="dialog" onClick={() => setAdding(true)}><Plus size={15} aria-hidden="true" />Add machine</button>
      </header>
      <UpdateAll rows={rows} refresh={refresh}>
        {stalled ? (
          <span role="alert">Your devices could not be read. <button type="button" className="mc-do" disabled={asking} onClick={async () => {
            setAsking(true)
            try { await refreshCloud() } catch { /* the line stays */ } finally { setAsking(false) }
          }}>Try again</button></span>
        ) : <>
          {!devicesAnswered && <span className="mc-late" role="status">Checking your devices…</span>}
          {alone && <span>Add a server or another computer to run chats there.</span>}
        </>}
      </UpdateAll>
      {newCount > 0 && <p className="machines-note">{joinedLine(newCount)}</p>}
      <section className="machines-directory" aria-label="Machines">
        <ul className="machines-list">
          {/* What was just asked for is not to be looked for under forty others. */}
          {runs.map((run) => (
            <li key={run.id}>
              <ListRow mark={<SystemMark device={{}} />} name={run.host} line={runLine(run)} privacy={privacy} aria-haspopup="dialog" onClick={() => setAdding(true)} />
            </li>
          ))}
          {rows.map(({ device, entry, chats: working }) => (
            <li key={device.id}>
              <ListRow
                {...rowOf(device)}
                mark={<SystemMark device={device} />}
                name={machineName(device)}
                system={systemName(device.platform)}
                word={activeMachineId && device.id === activeMachineId ? 'In use' : joined.has(device.id) ? 'New' : null}
                line={rowLine({ device, entry, chats: working, here: here(device), kept })}
              />
            </li>
          ))}
        </ul>
      </section>
      {others.length > 0 && (
        <section className="machines-others" aria-labelledby="machines-others-title">
          <Section id="machines-others-title">Other devices</Section>
          <ul className="machines-list">
            {others.filter((device) => !folded.includes(device)).map((device) => (
              <li key={device.id}>
                <ListRow
                  {...rowOf(device)}
                  mark={<SystemMark device={device} />}
                  name={text(device.name) || 'Unnamed device'}
                  system={isBrowser(device) || (web && device.id === me) ? 'Browser' : isPhone(device) ? platformLabel(text(device.platform)) : systemName(device.platform)}
                  word={joined.has(device.id) ? 'New' : null}
                  line={otherLine(device, me, web)}
                />
              </li>
            ))}
          </ul>
          {folded.length > 0 && <button type="button" className="mc-do is-quiet" onClick={() => setEveryBrowser(true)}>Show {folded.length} older browsers</button>}
        </section>
      )}
    </div>
  )
  return (
    <div
      className="machines"
      data-embedded={embedded || undefined}
      data-wide={wide || undefined}
      ref={view}
      onKeyDown={(event) => { if (inline && event.key === 'Escape' && !event.defaultPrevented && !event.target.closest('[role="dialog"]')) { event.preventDefault(); setOpenId(null) } }}
    >
      <div className="machines-content">
        <PhoneAction icon={Plus} label="Add a machine" aria-haspopup="dialog" onClick={() => setAdding(true)} />
        {!inline && list}
        {(inline || wide) && (
          <div className="machines-detail" key={open?.device.id ?? 'none'}>
            {open && <MachinePage {...page} beside={wide} addFirst={alone} />}
          </div>
        )}
      </div>
      {open && phone && <PhoneMachinePage key={open.device.id} {...page} />}
      {adding && <AddMachineModal web={web} onAdded={(id) => setAdded((before) => [...before, id])} onNewChat={onNewChat} onClose={() => setAdding(false)} />}
    </div>
  )
}
