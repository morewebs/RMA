import { useState } from 'react'
import { CaretDown, CaretUp } from '@phosphor-icons/react'
import { hasTauri } from './platform.js'
import { DEFAULT_SHORTCUTS, SHORTCUTS } from './sidebar-tools.js'
import Toggle from './Toggle.jsx'

function allRows(tools) {
  return [...tools, ...Object.keys(SHORTCUTS).filter(id => !tools.includes(id))]
}

export default function SidebarShortcutsSetting({ tools, onChange }) {
  // Keep a switch under the pointer when it is turned off and back on.
  const [order, setOrder] = useState(() => allRows(tools))
  const rows = order.filter(id => id !== 'browser' || hasTauri)
  const shown = rows.filter(id => tools.includes(id))
  function move(id, neighbor) {
    const next = [...order]
    next[order.indexOf(id)] = neighbor
    next[order.indexOf(neighbor)] = id
    if (onChange(next.filter(tool => tools.includes(tool)))) setOrder(next)
  }
  return (
    <section className="stg-shortcuts" aria-label="Sidebar shortcuts" data-stg="appearance-sidebar-tools">
      <div className="stg-shortcuts-head">
        <h3 className="pn-section">Sidebar shortcuts</h3>
        <button className="pn-btn" type="button" onClick={() => {
          if (onChange(DEFAULT_SHORTCUTS)) setOrder(allRows(DEFAULT_SHORTCUTS))
        }}>Reset to defaults</button>
      </div>
      <p className="pn-detail">Choose what appears above Projects on this device. Machines appears only in Cloud mode.</p>
      <div className="pn-list pn-list--tight">
        {rows.map(id => {
          const label = SHORTCUTS[id]
          const index = shown.indexOf(id)
          const checked = index >= 0
          return (
            <div key={id} className="pn-row">
              <span className="pn-name">{label}</span>
              <div className="stg-shortcut-controls">
                {checked && <>
                  <button type="button" disabled={index === 0} aria-label={`Move ${label} up`}
                    onClick={() => move(id, shown[index - 1])}><CaretUp size={14} /></button>
                  <button type="button" disabled={index === shown.length - 1} aria-label={`Move ${label} down`}
                    onClick={() => move(id, shown[index + 1])}><CaretDown size={14} /></button>
                </>}
                <Toggle label={label} checked={checked} onChange={() =>
                  onChange(order.filter(tool => tool === id ? !checked : tools.includes(tool)))} />
              </div>
            </div>
          )
        })}
      </div>
    </section>
  )
}
