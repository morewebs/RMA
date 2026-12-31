import { useState } from 'react'
import { CaretDown, Chats, Desktop } from '@phosphor-icons/react'
import PickerMenu from '../PickerMenu.jsx'
import { useConsole } from '../state/console.jsx'
import { machinesOf } from './devices.js'

export default function DeviceScopePicker({ scope, onSelect, onManage, onContextMenu, missingSources, moreAnchor, onDismiss }) {
  const { devices, devicesAnswered } = useConsole()
  const [opener, setOpener] = useState(moreAnchor ?? null)
  const close = () => moreAnchor ? onDismiss() : setOpener(null)
  const machines = machinesOf({ devices })
  const selected = machines.find((device) => device.id === scope)
  const name = scope ? selected?.name ?? 'Device unavailable' : 'All devices'
  const note = devicesAnswered && !machines.length ? 'No computers linked yet.'
    : missingSources > 0 && !scope ? 'Some devices could not be reached.' : undefined
  return <>
    {!moreAnchor && <div>
      <button type="button" className="side-tile sb-tool-tile rma-scope-shortcut" aria-label={'Chat scope: ' + name}
        onContextMenu={onContextMenu} aria-haspopup="listbox" aria-expanded={Boolean(opener)} onClick={(event) => setOpener(opener ? null : event.currentTarget)}>
        <Desktop size={18} aria-hidden="true" /><span className={`rma-scope-name${scope ? ' pv' : ''}`}>{name}</span>
        <CaretDown size={13} className="rma-scope-caret" aria-hidden="true" />
      </button>
    </div>}
    {opener && <PickerMenu label="Chat scope" selectedId={scope ?? 'all'} opener={opener}
      onClose={close} onChoose={(id) => { close(); onSelect(id === 'all' ? null : id) }}
      items={[{ id: 'all', name: 'All devices' }, ...machines.map((device) => ({
        id: device.id, name: device.name, detail: device.online ? 'Online' : 'Offline', veiled: true,
      }))]}
      renderIcon={(item) => item.id === 'all' ? <Chats size={18} /> : <Desktop size={18} />}
      hideSearch={machines.length < 5} note={note} portal
      footer={<button type="button" onClick={() => { close(); onManage() }}>Manage devices</button>} />}
  </>
}
