// A folder's rows, or its pictures as tiles. Only what is near the screen is
// drawn, so a folder of ten thousand files opens like one of ten.

import { useCallback, useEffect, useImperativeHandle, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { Check, DotsThree } from '@phosphor-icons/react'
import { createHold } from '../../phone/message-press.js'
import { haptic } from '../../haptics.js'
import { EntryIcon } from './icons.jsx'
import NameField from './NameField.jsx'
import { joinPath } from './paths.js'
import Tile from './Tile.jsx'
import { changeWord, kindOf, sizeWord, splitName, timeWord } from './rows.js'
import { all, extend, moveTo, only, rowForKey, toggle } from './selection.js'

const SPARE = 8
const TILE = { desk: 148, phone: 104 }
const GAP = 3
export const DRAG_TYPE = 'application/x-rma-files'

function useWindow(scroller, count, height, across) {
  const [range, setRange] = useState({ from: 0, to: 40 })
  const measure = useCallback(() => {
    const box = scroller.current
    if (!box) return
    const lines = Math.ceil(count / across)
    const from = Math.max(0, Math.floor(box.scrollTop / height) - SPARE)
    const to = Math.min(lines, Math.ceil((box.scrollTop + box.clientHeight) / height) + SPARE)
    setRange((was) => (was.from === from && was.to === to ? was : { from, to }))
  }, [scroller, count, height, across])
  useLayoutEffect(measure, [measure])
  useEffect(() => {
    const box = scroller.current
    if (!box) return undefined
    const watch = new ResizeObserver(measure)
    watch.observe(box)
    box.addEventListener('scroll', measure, { passive: true })
    return () => { watch.disconnect(); box.removeEventListener('scroll', measure) }
  }, [scroller, measure])
  return range
}

function Name({ row, whole }) {
  const [start, end] = whole ? [row.name, ''] : splitName(row.name, row.folder)
  return <span className="fm-name pv" title={row.name}><span>{start}</span>{end && <span className="fm-name-end">{end}</span>}{row.link && <small>link</small>}</span>
}

export default function FileList({
  handle, rows, changes = {}, unsaved, cutNames, tiles, phone, selection, onSelection, naming, onNamed, onNameCancel, folder, opened,
  onOpen, onMenu, onKey, onEdge, selecting = false, load, dragRows, dropOn, dropping, label, foot = null,
}) {
  const scroller = useRef(null)
  const [width, setWidth] = useState(0)
  const order = useMemo(() => rows.map((row) => row.name), [rows])
  const across = tiles ? Math.max(2, Math.floor((width + GAP) / (TILE[phone ? 'phone' : 'desk'] + GAP))) : 1
  const height = tiles ? (width ? (width + GAP) / across : 150) : phone ? 48 : 30
  const range = useWindow(scroller, rows.length, height, across)
  const picking = selecting || selection.names.length > 0
  const chosen = useMemo(() => new Set(selection.names), [selection.names])
  const typed = useRef({ text: '', at: 0 })

  useLayoutEffect(() => {
    const box = scroller.current
    const watch = new ResizeObserver(([entry]) => setWidth(Math.round(entry.contentRect.width)))
    watch.observe(box)
    return () => watch.disconnect()
  }, [])

  const reveal = useCallback((name) => {
    const box = scroller.current
    const i = order.indexOf(name)
    if (!box || i < 0) return
    const top = Math.floor(i / across) * height
    if (top < box.scrollTop) box.scrollTop = top
    else if (top + height > box.scrollTop + box.clientHeight) box.scrollTop = top + height - box.clientHeight + 4
  }, [order, across, height])
  useImperativeHandle(handle, () => ({ reveal, focus: () => scroller.current?.focus({ preventScroll: true }), get top() { return scroller.current?.scrollTop ?? 0 }, set top(value) { if (scroller.current) scroller.current.scrollTop = value } }), [reveal])
  // Brought into sight once: a list that is read again stays where it was scrolled to.
  const shown = useRef(null)
  useEffect(() => {
    const at = selection.at === null ? null : `${folder}\n${selection.at}`
    if (at === shown.current || (at !== null && !order.includes(selection.at))) return
    shown.current = at
    if (at !== null) reveal(selection.at)
  }, [selection.at, folder, order, reveal])

  // A finger held on a row chooses it, and then each tap adds or takes one.
  const latest = useRef(null)
  latest.current = (name) => { haptic('tick'); onSelection(toggle(selection, name)) }
  const pressed = useRef(false)
  const hold = useMemo(() => createHold({
    find: (target) => target.closest?.('[data-row]')?.dataset.row ?? null,
    held: (name) => { pressed.current = true; latest.current(name) },
  }), [])
  useEffect(() => hold.cancel, [hold])

  const press = (event, row) => {
    if (pressed.current) { pressed.current = false; return }
    if (event.shiftKey) onSelection(extend(selection, order, row.name))
    else if (event.ctrlKey || event.metaKey || (phone && picking)) onSelection(toggle(selection, row.name))
    else { onSelection(moveTo({ names: [], from: row.name }, row.name)); onOpen(row) }
  }

  const keys = (event) => {
    if (event.target !== scroller.current) return
    const { key, ctrlKey, metaKey, shiftKey, altKey } = event
    const mod = ctrlKey || metaKey
    const next = altKey || (mod && key !== 'Home' && key !== 'End') ? null
      : rowForKey(key, order, selection.at, Math.max(1, Math.floor((scroller.current.clientHeight / height) - 1)) * across, across)
    const row = rows.find((each) => each.name === selection.at)
    if (next !== null && next === selection.at && !shiftKey && /^Arrow(Up|Down)$/.test(key) && onEdge?.(key === 'ArrowDown' ? 1 : -1)) { /* went on there */ }
    else if (next !== null) onSelection(shiftKey ? extend(selection, order, next) : { names: [], at: next, from: next })
    else if (key === 'Enter' && row && !mod && !altKey) onOpen(row)
    else if (key === ' ' && row) onSelection(toggle(selection, row.name))
    else if (mod && key.toLowerCase() === 'a') onSelection(all(order, selection))
    else if (key === 'Escape' && picking) onSelection({ names: [], at: selection.at, from: selection.at })
    else if ((key === 'ContextMenu' || (key === 'F10' && shiftKey)) && row) {
      const box = scroller.current.querySelector(`[data-row="${CSS.escape(row.name)}"]`)?.getBoundingClientRect()
      onMenu({ x: (box?.left ?? 0) + 28, y: box?.bottom ?? 0 }, row)
    } else if (key.length === 1 && key !== '/' && !mod && !altKey) {
      const now = Date.now()
      typed.current = { text: now - typed.current.at > 900 ? key : typed.current.text + key, at: now }
      const found = order.find((name) => name.toLowerCase().startsWith(typed.current.text.toLowerCase()))
      if (found) onSelection({ names: [], at: found, from: found })
    } else if (!onKey(event)) return
    event.preventDefault()
  }

  const menu = (event, row) => {
    event.preventDefault()
    event.stopPropagation()
    if (phone) return
    if (row && !chosen.has(row.name)) onSelection({ names: [], at: row.name, from: row.name })
    onMenu({ x: event.clientX, y: event.clientY }, row)
  }

  const fresh = naming?.kind === 'new'
  const at = (i) => (tiles
    ? { transform: `translate(${(i % across) * height}px, ${Math.floor(i / across) * height}px)`, width: height - GAP, height: height - GAP }
    : { transform: `translateY(${i * height}px)`, height })

  return (
    <div className="fm-list" data-phone={phone || undefined} data-picking={picking || undefined} data-drop={dropping === folder || undefined}
      ref={scroller} role="listbox" data-swipe="" tabIndex={0} aria-multiselectable="true" aria-label={label}
      aria-activedescendant={selection.at ? `fm-${order.indexOf(selection.at)}` : undefined}
      onKeyDownCapture={(event) => { event.currentTarget.dataset.keys = '' }} onPointerDownCapture={(event) => { delete event.currentTarget.dataset.keys }}
      onKeyDown={keys} onContextMenu={(event) => menu(event, null)} {...dropOn(folder)}
      onClick={(event) => { if (!event.target.closest('[data-row], .fm-new, .fm-foot-note') && picking) onSelection({ names: [], at: null, from: null }) }}>
      {fresh && (
        <div className="fm-new">
          <EntryIcon entry={{ name: '', folder: naming.folder }} size={phone ? 20 : 16} />
          <NameField folder={folder} isFolder={naming.folder} value="" busy={naming.busy} error={naming.error} onDone={onNamed} onCancel={onNameCancel}
            label={naming.folder ? 'Name of the new folder' : 'Name of the new file'} />
        </div>
      )}
      <div className={tiles ? 'fm-tiles' : 'fm-rows'} style={{ height: Math.ceil(rows.length / across) * height }}
        onPointerDown={phone ? hold.down : undefined} onPointerMove={phone ? hold.move : undefined} onPointerUp={phone ? hold.cancel : undefined} onPointerCancel={phone ? hold.cancel : undefined}>
        {rows.slice(range.from * across, range.to * across).map((row, n) => {
          const i = range.from * across + n
          const change = changeWord(changes[row.name])
          const props = {
            id: `fm-${i}`, 'data-row': row.name, role: 'option', 'aria-selected': chosen.has(row.name), style: at(i),
            'data-at': selection.at === row.name || undefined, 'data-open': opened === row.name || undefined, 'data-cut': cutNames?.has(row.name) || undefined,
            onClick: (event) => press(event, row), onContextMenu: (event) => menu(event, row),
          }
          const drag = phone || naming?.name === row.name ? {} : { draggable: true, onDragStart: (event) => dragRows(event, row, chosen) }
          if (tiles && !row.folder && kindOf(row.name) === 'picture') {
            return <Tile key={row.name} row={row} load={load} {...props} {...drag} chosen={chosen.has(row.name)} onTick={() => onSelection(toggle(selection, row.name))} />
          }
          const said = unsaved?.(row.name) ? 'not saved' : change
          return (
            <div key={row.name} className={tiles ? 'fm-row fm-row--tile' : 'fm-row'} {...props} {...drag} {...(row.folder ? dropOn(joinPath(folder, row.name)) : {})} data-drop={(row.folder && dropping === joinPath(folder, row.name)) || undefined} data-hidden={row.hidden || undefined}>
              <span className="fm-mark" aria-hidden="true" onClick={(event) => { event.stopPropagation(); if (pressed.current) { pressed.current = false; return } onSelection(event.shiftKey ? extend(selection, order, row.name) : picking ? toggle(selection, row.name) : only(row.name)) }}>
                <EntryIcon entry={row} size={phone ? 20 : 16} />
                <span className="fm-tick"><Check size={11} weight="bold" /></span>
              </span>
              {naming?.kind === 'rename' && naming.name === row.name ? (
                <NameField folder={folder} isFolder={row.folder} value={row.name} busy={naming.busy} error={naming.error} onDone={onNamed} onCancel={onNameCancel} label={`New name for ${row.name}`} />
              ) : (
                <>
                  <Name row={row} whole={tiles} />
                  <span className="fm-change" data-change={said ?? undefined}>{said}</span>
                  <span className="fm-time">{timeWord(row.modified_ms)}</span>
                  <span className="fm-size">{row.folder ? '' : sizeWord(row.size)}</span>
                  {!phone && !tiles && (
                    <button type="button" className="fm-more" tabIndex={-1} aria-hidden="true" onClick={(event) => {
                      event.stopPropagation()
                      const box = event.currentTarget.getBoundingClientRect()
                      if (!chosen.has(row.name)) onSelection({ names: [], at: row.name, from: row.name })
                      onMenu({ x: box.left, y: box.bottom + 4 }, row)
                    }}><DotsThree size={16} weight="bold" /></button>
                  )}
                </>
              )}
            </div>
          )
        })}
      </div>
      {foot}
    </div>
  )
}
