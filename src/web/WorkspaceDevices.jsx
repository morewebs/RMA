import { useEffect, useState } from 'react'
import { Browser, CaretRight, DesktopTower, DeviceMobile, Monitor, Plus, WarningCircle } from '@phosphor-icons/react'
import AddMachineModal from '../AddMachineModal.jsx'
import MachineModal from '../MachineModal.jsx'
import { isPhone, platformLabel } from '../cloud.js'
import { joinedLine, useJoined } from '../new-devices.js'
import { usePrivacyMode } from '../privacy.js'
import { text } from '../shape.js'
import { useConsole } from '../state/console.jsx'
import { linkedDeviceGroups } from './workspace-settings.js'

function DeviceRows({ rows, joined, activeMachineId, thisDevice, onOpen }) {
  const privacy = usePrivacyMode()
  return <ul className="wst-device-list">{[...rows].sort((a, b) => Number(joined.has(b.id)) - Number(joined.has(a.id))).map((device) => {
    const browser = device.kind === 'web' || device.platform === 'web'
    const Icon = device.kind === 'machine' ? DesktopTower : browser ? Browser : isPhone(device) ? DeviceMobile : Monitor
    const name = text(device.name).trim() || 'Unnamed device'
    const platform = browser ? 'Web browser' : platformLabel(text(device.platform)) || 'Unknown platform'
    const version = text(device.app_version)
    const warning = device.problem === 'key_changed'
    return <li key={device.id}>
      <button type="button" className="wst-device" aria-haspopup="dialog" onClick={() => onOpen(device.id)} title={privacy ? undefined : name}>
        <span className="wst-icon-box"><Icon size={20} aria-hidden="true" /></span>
        <span className="wst-device-identity">
          <strong className="pv">{name}</strong>
          <span className="wst-device-meta">
            <span>{platform}{!browser && version ? ' · ' + version : ''}</span>
            {joined.has(device.id) && <span className="wst-new">New</span>}
            {device.id === thisDevice && <span className="wst-tag">{browser ? 'This browser' : 'This device'}</span>}
            {device.id === activeMachineId && <span className="wst-tag">Current workspace</span>}
          </span>
        </span>
        <span className="wst-device-status" data-state={warning ? 'warning' : device.online ? 'online' : 'offline'}>
          {warning ? <><WarningCircle size={14} aria-hidden="true" /> Key changed</> : device.online ? 'Online' : 'Offline'}
        </span>
        <CaretRight className="wst-device-arrow" size={15} aria-hidden="true" />
      </button>
    </li>
  })}</ul>
}

export default function WorkspaceDevices({ activeMachineId, onPickMachine, openDevice }) {
  const { devices, devicesAnswered, thisDevice, cloud, connection, refreshCloud } = useConsole()
  const [adding, setAdding] = useState(false)
  const [openId, setOpenId] = useState(() => openDevice?.id ?? null)
  const [retrying, setRetrying] = useState(false)
  useEffect(() => { if (openDevice) setOpenId(openDevice.id) }, [openDevice])
  const ownBrowser = cloud?.device
  const directory = Array.isArray(devices) ? devices : []
  const rows = ownBrowser?.id && !directory.some(device => device?.id === ownBrowser.id)
    ? [ownBrowser, ...directory] : directory
  const { machine, currentBrowser, other, browsers } = linkedDeviceGroups(rows, thisDevice ?? ownBrowser?.id)
  const open = rows.find(device => device?.id === openId)
  const online = machine.filter(device => device.online && device.problem !== 'key_changed').length
  const joined = useJoined({ cloud, devices, thisDevice })
  const newCount = rows.filter((device) => joined.has(device?.id)).length
  const props = { joined, activeMachineId, thisDevice: thisDevice ?? ownBrowser?.id, onOpen: setOpenId }
  const failed = connection?.state === 'error' || connection?.state === 'disconnected'
  return <>
    <div className="wst-section-bar">
      <div><h3>Machines</h3><p>Computers that run your chats.</p></div>
      <button type="button" className="wst-button wst-primary" aria-haspopup="dialog" onClick={() => setAdding(true)}><Plus size={16} aria-hidden="true" /> Add a device</button>
    </div>
    {newCount > 0 && <p className="wst-roster-count">{joinedLine(newCount)}</p>}
    {failed && <div className="wst-feedback" role="alert"><span>Couldn't refresh your devices.</span>
      <button type="button" className="wst-button" disabled={retrying} onClick={async () => {
        setRetrying(true)
        try { await refreshCloud() } catch { /* the connection state shows the error */ } finally { setRetrying(false) }
      }}>{retrying ? 'Retrying…' : 'Try again'}</button>
    </div>}
    {machine.length > 0 ? <>
      <p className="wst-roster-count">{online} of {machine.length} online</p>
      <DeviceRows rows={machine} {...props} />
    </> : <div className="wst-empty wst-machine-empty">
      <span className="wst-icon-box"><DesktopTower size={22} aria-hidden="true" /></span>
      <div><strong>{!devicesAnswered ? failed ? 'Device list unavailable' : 'Checking for machines…' : 'No machines linked'}</strong>
        <p>{devicesAnswered ? 'Add a computer running RMA to start and continue chats from this browser.' : 'Your linked computers will appear here.'}</p></div>
    </div>}
    {(currentBrowser || other.length > 0 || browsers.length > 0) && <section className="wst-section">
      <div className="wst-section-bar"><div><h3>Other devices</h3><p>Devices signed in to RMA that don't run chats.</p></div></div>
      {(currentBrowser || other.length > 0) && <DeviceRows rows={[...(currentBrowser ? [currentBrowser] : []), ...other]} {...props} />}
      {browsers.length > 0 && <details className="wst-browser-list" open={browsers.some(({ id }) => joined.has(id)) || undefined}>
        <summary><Browser size={19} aria-hidden="true" /> <span>Other browsers</span> <span className="wst-count">{browsers.length}</span><CaretRight className="wst-browser-arrow" size={15} aria-hidden="true" /></summary>
        <DeviceRows rows={browsers} {...props} />
      </details>}
    </section>}
    {adding && <AddMachineModal onClose={() => setAdding(false)} />}
    {open && <MachineModal device={open} web activeMachineId={activeMachineId} onPickMachine={onPickMachine} onClose={() => setOpenId(null)} />}
  </>
}
