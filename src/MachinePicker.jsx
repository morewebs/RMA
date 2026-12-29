// The one way a page's machine is chosen: its name, and a menu of the others.

import { useState } from 'react'
import { CaretDown, Desktop } from '@phosphor-icons/react'
import PickerMenu from './PickerMenu.jsx'

export default function MachinePicker({ machines, machine, onMachine: choose, className, picker }) {
  const [opener, setOpener] = useState(null)
  const current = machines.find((each) => each.id === machine) ?? machines[0]
  return (
    <div className={className}>
      <button type="button" data-picker={picker} aria-haspopup="listbox" aria-expanded={Boolean(opener)} title="Machine"
        onClick={(event) => setOpener(opener ? null : event.currentTarget)}>
        <Desktop size={14} aria-hidden="true" /><span className="pv">{current?.name}</span>
        {current && !current.online && <small>Offline</small>}
        <CaretDown size={11} aria-hidden="true" />
      </button>
      {opener && (
        <PickerMenu label="Machine" portal opener={opener} hideSearch={machines.length < 8} selectedId={current?.id ?? ''}
          items={machines.map(({ id, name, online }) => ({ id: id ?? '', name: online ? name : `${name} (offline)` }))}
          onChoose={(id) => { setOpener(null); choose(id || null) }} onClose={() => setOpener(null)} />
      )}
    </div>
  )
}
