// The / and @ menu that floats over a composer: crisp two-line command rows,
// matched-substring highlight, quiet origin labels, and unavailable commands
// tucked cleanly into a collapsible footer drawer unless nothing usable matches.
// The textarea keeps focus - the menu never takes it.

import { Fragment, useEffect, useRef, useState } from 'react'
import { CaretDown } from '@phosphor-icons/react'
import BotFace from './BotFace.jsx'
import { matchRange } from './composer-menus.js'
import './composer-menus.css'

const ORIGIN_LABEL = {
  custom: 'Custom',
  plugin: 'Plugin',
  MCP: 'MCP',
}

function friendlyWhy(text) {
  if (!text) return 'Unavailable on this App'
  return text.replace(/\bharnesses\b/gi, 'Apps').replace(/\bharness\b/gi, 'App')
}

function HighlightedLabel({ label, query, personal }) {
  const range = matchRange(label, query)
  const cls = personal ? 'cm-label pv' : 'cm-label'
  if (!range) return <span className={cls}>{label}</span>
  return (
    <span className={cls}>
      {label.slice(0, range.start)}
      <mark className="cm-match">{label.slice(range.start, range.end)}</mark>
      {label.slice(range.end)}
    </span>
  )
}

export default function ComposerMenu({ items, active, query = '', kind = '/', onPick, onHover }) {
  const listRef = useRef(null)
  const [showUnavailable, setShowUnavailable] = useState(false)

  // Collapse the unavailable drawer again whenever the query changes.
  useEffect(() => {
    setShowUnavailable(false)
  }, [query, kind])

  useEffect(() => {
    listRef.current?.querySelector('[data-active="true"]')?.scrollIntoView({ block: 'nearest' })
  }, [active])

  const usable = []
  const unavailable = []
  const notes = []
  for (let i = 0; i < items.length; i += 1) {
    const item = items[i]
    if (item.note) notes.push({ item, index: i })
    else if (item.disabled) unavailable.push({ item, index: i })
    else usable.push({ item, index: i })
  }

  // If nothing usable matches, surface the unavailable matches immediately so
  // typing e.g. `/plan` explains why it cannot run here.
  const expandUnavailable = showUnavailable || usable.length === 0

  const renderRow = (item, index) => {
    const personal = item.kind === 'file' || item.kind === 'chat' || item.kind === 'bot'
    const isActive = index === active && !item.disabled
    const origin = item.badge ? (ORIGIN_LABEL[item.badge] ?? item.badge) : null
    const subline = item.disabled ? friendlyWhy(item.why) : item.detail
    const compact = !subline
    return (
      <div
        key={item.key}
        role="option"
        aria-selected={isActive}
        aria-disabled={item.disabled || undefined}
        data-active={isActive}
        className={`cm-item${compact ? ' is-compact' : ''}${isActive ? ' on' : ''}${item.disabled ? ' off' : ''}`}
        onMouseEnter={() => {
          if (!item.disabled) onHover(index)
        }}
        onClick={() => {
          if (!item.disabled) onPick(item)
        }}
      >
        <div className="cm-item-top">
          {item.bot && <BotFace botId={item.bot.id} avatar={item.bot.avatar} />}
          <HighlightedLabel label={item.label} query={query} personal={personal} />
          {item.hint && <span className="cm-hint">{item.hint}</span>}
          {origin && <span className="cm-origin">{origin}</span>}
          {isActive && <span className="cm-enter" aria-hidden="true">↵</span>}
        </div>
        {subline && <div className="cm-detail">{subline}</div>}
      </div>
    )
  }

  let currentGroup = null
  return (
    <div
      className="cm-menu"
      role="listbox"
      // A click on the menu must not blur the textarea.
      onMouseDown={(e) => e.preventDefault()}
    >
      <div className="cm-list" ref={listRef}>
        {usable.map(({ item, index }) => {
          const header = item.group && item.group !== currentGroup ? item.group : null
          if (header) currentGroup = header
          return (
            <Fragment key={item.key}>
              {header && <div className="cm-group">{header}</div>}
              {renderRow(item, index)}
            </Fragment>
          )
        })}

        {expandUnavailable && unavailable.length > 0 && (
          <>
            <div className="cm-group cm-group--muted">Unavailable on this App</div>
            {unavailable.map(({ item, index }) => renderRow(item, index))}
          </>
        )}

        {notes.map(({ item }) => (
          <div key={item.key} className="cm-note">
            {item.detail}
          </div>
        ))}
      </div>

      <div className="cm-foot">
        <div className="cm-keys" aria-hidden="true">
          <span><kbd>↑↓</kbd> navigate</span>
          <span><kbd>↵</kbd> pick</span>
          <span><kbd>esc</kbd> close</span>
        </div>
        {usable.length > 0 && unavailable.length > 0 && (
          <button
            type="button"
            className={`cm-unavail-toggle${showUnavailable ? ' open' : ''}`}
            aria-expanded={showUnavailable}
            onClick={() => setShowUnavailable((open) => !open)}
          >
            <span>{unavailable.length} unavailable</span>
            <CaretDown size={13} aria-hidden="true" />
          </button>
        )}
      </div>
    </div>
  )
}
