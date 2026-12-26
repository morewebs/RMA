import { useCallback, useId, useLayoutEffect, useRef, useState } from 'react'
import { ArrowDown, ArrowUp, DotsSixVertical } from '@phosphor-icons/react'
import PickerMenu from './PickerMenu.jsx'
import { hasTauri } from './platform.js'
import { DEFAULT_SHORTCUTS, SHORTCUTS, moveSidebarShortcut, shortcutShown } from './sidebar-tools.js'
import Toggle from './Toggle.jsx'
import { useSidebarShortcutDrag } from './use-sidebar-shortcut-drag.js'

function allRows(tools) {
  return [...tools, ...Object.keys(SHORTCUTS).filter(id => !tools.includes(id))]
}

export default function SidebarShortcutsSetting({ tools, onChange, web = false }) {
  // Keep a switch under the pointer when it is turned off and back on.
  const [order, setOrder] = useState(() => allRows(tools))
  const [picker, setPicker] = useState(null)
  const [announcement, setAnnouncement] = useState('')
  const instructions = useId()
  const focusAfterMove = useRef(null)
  const closePicker = useCallback(() => setPicker(null), [])
  const rows = order.filter(id => (id !== 'browser' || hasTauri) && shortcutShown(id, { web }))
  const shown = rows.filter(id => tools.includes(id))
  const pickedIndex = picker ? shown.indexOf(picker.id) : -1
  function commit(next, id, grip) {
    if (next === order) return
    const enabled = next.filter(tool => tools.includes(tool))
    if (!onChange(enabled)) return
    focusAfterMove.current = grip
    setOrder(next)
    const position = enabled.filter(tool => shown.includes(tool)).indexOf(id) + 1
    setAnnouncement(`${SHORTCUTS[id]} moved to position ${position} of ${shown.length}.`)
  }
  const drag = useSidebarShortcutDrag(order, shown, commit)
  useLayoutEffect(() => {
    focusAfterMove.current?.focus({ preventScroll: true })
    focusAfterMove.current = null
  }, [order])

  function moveWithButton(id, target, grip) {
    drag.cancel()
    closePicker()
    commit(moveSidebarShortcut(order, shown, id, target), id, grip)
  }

  return (
    <section className="stg-shortcuts" aria-label="Sidebar shortcuts" data-stg="appearance-sidebar-tools">
      <div className="stg-shortcuts-head">
        <h3 className="stg-list-heading">Sidebar shortcuts</h3>
        <button className="pn-btn" type="button" onClick={() => {
          drag.cancel()
          closePicker()
          if (onChange(DEFAULT_SHORTCUTS)) {
            setOrder(allRows(DEFAULT_SHORTCUTS))
            setAnnouncement('')
          }
        }}>Reset to defaults</button>
      </div>
      <p className="pn-detail">
        Shown above Projects on this device. Bots stays in place, the others scroll with your chats, and More opens most of the rest. <span id={instructions}>Drag to reorder, or focus a handle and use the arrow keys.</span> Automations and Machines are never in More, so turn them on here. Machines shows in Cloud.
      </p>
      <div className="pn-list pn-list--tight stg-shortcut-list" {...drag.events}>
        {rows.map(id => {
          const label = SHORTCUTS[id]
          const index = shown.indexOf(id)
          const checked = index >= 0
          const above = shown[index - 1]
          const below = shown[index + 1]
          const open = picker?.id === id
          return (
            <div key={id} className="pn-row" data-shortcut={id}>
              <div className="stg-shortcut-lead">
                {checked && shown.length > 1 ? (
                  <button
                    type="button"
                    className="stg-shortcut-grip"
                    data-picker="reorder-shortcut"
                    data-swipe-ignore
                    aria-label={`Reorder ${label}`}
                    aria-describedby={instructions}
                    aria-keyshortcuts="ArrowUp ArrowDown"
                    aria-haspopup="menu"
                    aria-expanded={open}
                    onPointerDown={(event) => { if (!picker) drag.start(event, id) }}
                    onClick={(event) => {
                      if (event.detail && drag.skipClick.current) return
                      drag.cancel()
                      setPicker(open ? null : { id, opener: event.currentTarget })
                    }}
                    onKeyDown={(event) => {
                      if (event.key !== 'ArrowUp' && event.key !== 'ArrowDown') return
                      event.preventDefault()
                      moveWithButton(id, event.key === 'ArrowUp' ? above : below, event.currentTarget)
                    }}
                  >
                    <DotsSixVertical size={18} weight="bold" aria-hidden="true" />
                  </button>
                ) : <span className="stg-shortcut-grip" data-still aria-hidden="true" />}
                <span className="pn-name">{label}</span>
              </div>
              <Toggle label={label} checked={checked} onChange={() => {
                drag.cancel()
                closePicker()
                onChange(order.filter(tool => tool === id ? !checked : tools.includes(tool)))
              }} />
            </div>
          )
        })}
      </div>
      {pickedIndex >= 0 && (
        <PickerMenu
          label={`Reorder ${SHORTCUTS[picker.id]}`}
          items={[
            { id: 'up', name: 'Move up', disabled: pickedIndex === 0, icon: ArrowUp },
            { id: 'down', name: 'Move down', disabled: pickedIndex === shown.length - 1, icon: ArrowDown },
          ]}
          renderIcon={({ icon: Icon }) => <Icon size={16} aria-hidden="true" />}
          onChoose={(direction) => moveWithButton(picker.id, shown[pickedIndex + (direction === 'up' ? -1 : 1)], picker.opener)}
          onClose={closePicker}
          opener={picker.opener}
          align="left"
          hideSearch
          presentation="actions"
        />
      )}
      <span className="stg-shortcut-announcement" role="status">{announcement}</span>
    </section>
  )
}
