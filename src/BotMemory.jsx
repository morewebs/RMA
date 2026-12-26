// What a bot carries from one conversation to the next: who keeps it, the
// notes themselves, and the versions before each change.

import { useState } from 'react'
import { ArrowCounterClockwise, CaretRight } from '@phosphor-icons/react'
import { PanelRow, useSaving } from './bot-panel-parts.jsx'
import { MEMORY_MODES, formatBytes, listMemorySnapshots } from './bots.js'
import { relativeTime } from './relative-time.js'

const sentence = (text) => text.charAt(0).toUpperCase() + text.slice(1)
const words = (count) => `${count} earlier ${count === 1 ? 'version' : 'versions'}`

/// `20261226T081500Z` as a time.
export function snapshotTime({ timestamp } = {}) {
  const [, year, month, day, hour, minute, second] = /^(\d{4})(\d\d)(\d\d)T(\d\d)(\d\d)(\d\d)Z$/.exec(timestamp ?? '') ?? []
  const at = year ? Date.UTC(year, month - 1, day, hour, minute, second) : Date.parse(timestamp ?? '')
  return Number.isFinite(at) ? at : null
}

export function BotMemory({ bot, editor, onSave, onUndo, onHistory }) {
  const saving = useSaving()
  const snapshots = listMemorySnapshots(bot.memory_history)
  const mode = MEMORY_MODES.find((each) => each.id === bot.config.memory_mode) ?? MEMORY_MODES[0]
  return (
    <div className="bp-section is-tall">
      <div className="bp-choice" role="radiogroup" aria-label="Who keeps its memory">
        <span>Kept by</span>
        {MEMORY_MODES.map((each) => (
          <button key={each.id} type="button" role="radio" aria-checked={each === mode} disabled={saving.busy}
            onClick={() => each !== mode && saving.run(() => onSave({ config: { memory_mode: each.id } }))}>{each.label}</button>
        ))}
      </div>
      <p className="bp-hint">{mode.note}</p>
      {saving.error && <p className="bp-error" role="alert">{saving.error}</p>}
      {editor}
      {snapshots.length > 0 && (
        <button type="button" className="bt-btn bt-btn--sm" disabled={saving.busy} onClick={() => saving.run(() => onUndo(bot.config.id))}>
          <ArrowCounterClockwise size={12} aria-hidden="true" />Undo last change
        </button>
      )}
      <PanelRow label="History" step="memory/history" detail={snapshots.length ? words(snapshots.length) : 'Every change is kept here'} onClick={onHistory} />
    </div>
  )
}

export function BotMemoryHistory({ bot, onRestore, onDone }) {
  const saving = useSaving()
  const [open, setOpen] = useState(null)
  const snapshots = listMemorySnapshots(bot.memory_history)
  if (!snapshots.length) return <div className="bp-section"><p className="bp-hint">Nothing here yet. Each time its memory changes, the version before it is kept.</p></div>
  return (
    <div className="bp-section">
      <p className="bp-hint">Each version is what the memory said before a change. Restoring one keeps the current version here too.</p>
      {saving.error && <p className="bp-error" role="alert">{saving.error}</p>}
      <ul className="bp-items bp-history">
        {snapshots.map((each) => {
          const at = snapshotTime(each)
          const shown = open === each.id
          const row = <span><b>{at ? sentence(relativeTime(at)) : each.id}</b><small>{formatBytes(each.size_bytes)}</small></span>
          return (
            <li key={each.id} className={shown ? 'is-open' : undefined}>
              {/* A machine lists its versions without their text. */}
              {typeof each.content === 'string' ? (
                <button type="button" aria-expanded={shown} onClick={() => setOpen(shown ? null : each.id)}><CaretRight size={12} aria-hidden="true" />{row}</button>
              ) : row}
              <button type="button" className="bt-btn bt-btn--sm" disabled={saving.busy}
                onClick={async () => { if (await saving.run(() => onRestore(bot.config.id, each.id))) onDone() }}>Restore</button>
              {shown && <pre className="pv">{each.content || 'Empty'}</pre>}
            </li>
          )
        })}
      </ul>
    </div>
  )
}
