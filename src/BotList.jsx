// The bots, as a list of conversations: a face, a name, the last thing said,
// and one mark. It is the left column on a wide window and the whole screen on
// a phone. A status is a mark: it never moves a row.

import { useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import {
  CaretLeft, DotsThree, Eye, EyeSlash, MagnifyingGlass, Pause, Play, Plus, PushPin, PushPinSlash, SquaresFour, UploadSimple, Users, X,
} from '@phosphor-icons/react'
import BotFace from './BotFace.jsx'
import { HarnessMark } from './brand-marks.jsx'
import ContextMenu from './ContextMenu.jsx'
import { STATUS_WORDS } from './bot-chats.js'

const SEARCH_FROM = 6

export function BotStatus({ status }) {
  if (!status) return null
  return (
    <span className={`bp-status bp-status--${status}`} title={STATUS_WORDS[status]}>
      <span className="bp-status-mark" aria-hidden="true">
        {status === 'paused' ? <Pause size={12} weight="fill" /> : status === 'needs' ? "!" : null}
      </span>
      <span className="bp-status-word">{STATUS_WORDS[status]}</span>
    </span>
  )
}

export function GroupFace({ bots = [], className = '' }) {
  const pair = bots.slice(0, 2)
  return (
    <span className={`bp-pair ${className}`} aria-hidden="true">
      {pair.map(({ config }) => <BotFace key={config.id} botId={config.id} avatar={config.avatar} />)}
      {pair.length === 0 && <Users size={18} />}
    </span>
  )
}

function Row({ row, active, onOpen, onMenu, drag }) {
  const { key, name, line, status, dim, pinned, face, app, appName } = row
  return (
    <button type="button" className={`bp-row${dim ? ' is-dim' : ''}${drag?.over === key ? ' is-drop' : ''}`}
      aria-current={active ? 'page' : undefined} data-bot={key} {...drag?.handlers(key)}
      onClick={() => onOpen(key)}
      onContextMenu={(event) => {
        if (!onMenu) return
        event.preventDefault()
        event.stopPropagation()
        onMenu({ x: event.clientX, y: event.clientY, key })
      }}>
      <span className="bp-row-face">
        {face}
        {app && <span className="bp-row-app" title={appName}><HarnessMark harness={app} size={12} /></span>}
      </span>
      <span className="bp-row-text">
        <span className="bp-row-name">
          <span className="pv">{name}</span>
          {pinned && <PushPin size={11} weight="fill" aria-label="Pinned" />}
        </span>
        <span className="bp-row-line pv">{line}</span>
      </span>
      <span className="bp-row-slot"><BotStatus status={status} /></span>
    </button>
  )
}

export default function BotList({
  target = null, bots, groups, active, screen, pending = false,
  hiddenCount, showHidden, onShowHidden,
  onOpen, onScreen, onImport, onBack, onReorder, onPin, onPause, onHide, machinePicker = null, away = null,
}) {
  const [query, setQuery] = useState('')
  const [menu, setMenu] = useState(null)
  const [rowMenu, setRowMenu] = useState(null)
  const [dragging, setDragging] = useState(null)
  const [over, setOver] = useState(null)
  const searchRef = useRef(null)
  const needle = query.trim().toLowerCase()
  const match = (row) => !needle || row.words.toLowerCase().includes(needle)
  const shown = bots.filter(match)
  const crews = groups.filter(match)

  const drag = needle || !onReorder ? null : {
    over: dragging && over !== dragging ? over : null,
    handlers: (key) => ({
      draggable: true,
      onDragStart: (event) => {
        event.dataTransfer.effectAllowed = 'move'
        event.dataTransfer.setData('text/x-rma-bot', key)
        setDragging(key)
      },
      onDragOver: (event) => {
        if (!dragging) return
        event.preventDefault()
        setOver(key)
      },
      onDragEnd: () => { setDragging(null); setOver(null) },
      onDrop: (event) => {
        if (!dragging) return
        event.preventDefault()
        if (dragging !== key) onReorder(dragging, key)
        setDragging(null)
        setOver(null)
      },
    }),
  }

  // Up and down walk the rows, as in any list of conversations.
  const walk = (event) => {
    if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return
    const rows = [...event.currentTarget.querySelectorAll('.bp-row')]
    const at = rows.indexOf(document.activeElement)
    const next = rows[Math.max(0, Math.min(rows.length - 1, at + (event.key === 'ArrowDown' ? 1 : -1)))]
    if (!next) return
    event.preventDefault()
    next.focus()
  }

  const menuRow = rowMenu && bots.find((row) => row.key === rowMenu.key)
  const content = (
    <div className={`bp-list${target ? '' : ' is-screen'}`}>
      <header className="bp-list-head">
        <button type="button" className="bp-icon" aria-label="Back to chats" title="Back to chats" onClick={onBack}>
          <CaretLeft size={16} aria-hidden="true" />
        </button>
        <h1>Bots</h1>
        <button type="button" className="bp-icon" aria-label="New bot" title={away ?? 'New bot'} disabled={Boolean(away)}
          aria-current={screen === 'new' ? 'page' : undefined} onClick={() => onScreen('new')}>
          <Plus size={16} aria-hidden="true" />
        </button>
        <button type="button" className="bp-icon" aria-label="More" title="More" aria-haspopup="menu" aria-expanded={Boolean(menu)}
          onClick={(event) => setMenu(menu ? null : event.currentTarget)}>
          <DotsThree size={18} weight="bold" aria-hidden="true" />
        </button>
      </header>
      {machinePicker}
      {bots.length >= SEARCH_FROM && (
        <label className="bp-search">
          <MagnifyingGlass size={14} aria-hidden="true" />
          <input ref={searchRef} type="search" value={query} onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === 'Escape' && query) { event.stopPropagation(); setQuery('') }
              if (event.key === 'Enter' && shown[0]) { onOpen(shown[0].key); setQuery('') }
            }}
            placeholder="Search bots" aria-label="Search bots" spellCheck={false} />
          {query && (
            <button type="button" aria-label="Clear search" onClick={() => { setQuery(''); searchRef.current?.focus() }}>
              <X size={12} aria-hidden="true" />
            </button>
          )}
        </label>
      )}
      <nav className="bp-rows" aria-label="Bots" aria-busy={pending || undefined} onKeyDown={walk}>
        {pending && [0, 1, 2].map((n) => <span key={n} className="bp-row bp-row--wait" aria-hidden="true"><i /><span><b /><b /></span></span>)}
        {shown.map((row) => <Row key={row.key} row={row} active={row.key === active} onOpen={onOpen} onMenu={setRowMenu} drag={drag} />)}
        {crews.length > 0 && <h2 className="bp-label">Groups</h2>}
        {crews.map((row) => <Row key={row.key} row={row} active={row.key === active} onOpen={onOpen} />)}
        {needle && !shown.length && !crews.length && <p className="bp-none">No bot matches that.</p>}
        {!needle && !pending && !bots.length && hiddenCount > 0 && <p className="bp-none">Every bot is hidden.</p>}
      </nav>
      {menu && (
        <ContextMenu anchor={menu} label="Bots" onClose={() => setMenu(null)} items={[
          { label: 'Groups', icon: <Users size={14} />, disabled: Boolean(away), onSelect: () => onScreen('groups') },
          { label: 'Templates', icon: <SquaresFour size={14} />, disabled: Boolean(away), onSelect: () => onScreen('templates') },
          { label: 'Import', icon: <UploadSimple size={14} />, disabled: Boolean(away), onSelect: onImport },
          ...(hiddenCount > 0 || showHidden ? [{ divider: true }, {
            label: showHidden ? 'Hide hidden' : `Show hidden (${hiddenCount})`,
            icon: showHidden ? <EyeSlash size={14} /> : <Eye size={14} />, onSelect: () => onShowHidden(!showHidden),
          }] : []),
        ]} />
      )}
      {menuRow && (
        <ContextMenu x={rowMenu.x} y={rowMenu.y} label={menuRow.name} onClose={() => setRowMenu(null)} items={[
          { label: menuRow.pinned ? 'Unpin' : 'Pin', icon: menuRow.pinned ? <PushPinSlash size={14} /> : <PushPin size={14} />, onSelect: () => onPin(menuRow.key) },
          { label: menuRow.paused ? 'Resume' : 'Pause', icon: menuRow.paused ? <Play size={14} /> : <Pause size={14} />, onSelect: () => onPause(menuRow.key) },
          { label: menuRow.hidden ? 'Unhide' : 'Hide', icon: menuRow.hidden ? <Eye size={14} /> : <EyeSlash size={14} />, onSelect: () => onHide(menuRow.key) },
        ]} />
      )}
    </div>
  )
  return target ? createPortal(content, target) : content
}

