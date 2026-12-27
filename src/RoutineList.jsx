// The routines of one bot or of all of them, and what they found: the same
// rows wherever they are listed, and the same editor behind each.

import { useCallback, useEffect, useRef, useState } from 'react'
import { Play, ThumbsDown, ThumbsUp, X } from '@phosphor-icons/react'
import Toggle from './Toggle.jsx'
import { errorCopy } from './error-copy.js'
import { relativeTime } from './relative-time.js'
import { needsAnEvent, readRoutines, routineBand, routineLine, runRoutine, switchRoutine } from './routines.js'
import './bots-place.css'
import './bot-panel.css'
import './routines.css'

const NOTHING = { rows: [], findings: [] }
/// How old what an event routine did may be while its list is on screen.
const AGAIN_MS = 30_000

/// Every routine this machine keeps, and what the bots noticed. `act` runs one
/// change and reads the list again.
export function useRoutines(api, wanted = true) {
  const [kept, setKept] = useState(NOTHING)
  const [known, setKnown] = useState(false)
  const [error, setError] = useState(null)
  const [busy, setBusy] = useState(null)
  const asked = useRef(0)
  const reload = useCallback(async () => {
    const turn = ++asked.current
    if (!api?.ready || typeof api.call !== 'function') return
    try {
      const next = await readRoutines(api)
      if (turn === asked.current) setKept(next)
    } catch (err) {
      if (turn === asked.current) setError(errorCopy(err))
    } finally {
      if (turn === asked.current) setKnown(true)
    }
  }, [api])
  useEffect(() => {
    if (wanted) void reload()
    return () => { asked.current += 1 }
  }, [wanted, reload])
  const watching = wanted && kept.rows.some((row) => row.event && row.enabled !== false)
  useEffect(() => {
    if (!watching) return undefined
    const timer = setInterval(() => { if (!document.hidden) void reload() }, AGAIN_MS)
    return () => clearInterval(timer)
  }, [watching, reload])
  const act = async (id, work) => {
    setBusy(id)
    setError(null)
    try {
      const result = await work()
      await reload()
      return result
    } catch (err) {
      setError(errorCopy(err))
      return undefined
    } finally {
      setBusy(null)
    }
  }
  return { ...kept, known, error, busy, reload, act }
}

export default function RoutineList({ api, list, rows, onEdit, onRan, children = null }) {
  return (
    <ul className="bp-items rt-items">
      {rows.map((row) => {
        const { text, trouble } = routineLine(row)
        const on = row.enabled !== false
        const unfinished = needsAnEvent(row)
        return (
          <li key={row.id} data-band={routineBand(row)} data-event={row.event ? '' : undefined}>
            <button type="button" aria-label={`Edit ${row.name}`} title={row.what || undefined} onClick={() => onEdit(row)}>
              <span><b className="pv">{row.name}</b><small className={`pv${trouble ? ' is-error' : ''}`}>{text}</small></span>
            </button>
            {row.kind === 'routine' && !unfinished && (
              <button type="button" className="bp-icon" disabled={list.busy === row.id} aria-label={`Run ${row.name} now`} title="Run now"
                onClick={async () => { const chat = await list.act(row.id, () => runRoutine(api, row)); if (chat) onRan?.(row, chat) }}><Play size={14} aria-hidden="true" /></button>
            )}
            <Toggle checked={on} pending={list.busy === row.id} label={`${on ? 'Pause' : 'Resume'} ${row.name}`} onChange={() => { if (unfinished && !on) onEdit(row); else void list.act(row.id, () => switchRoutine(api, row, !on)) }} />
          </li>
        )
      })}
      {children}
    </ul>
  )
}

/// What the bots noticed on their own. The answer teaches them what to raise.
export function RoutineFindings({ api, list, findings, nameOf = null }) {
  if (!findings.length) return null
  const answer = (item, action, body) => list.act(item.id, () => api.call('POST', `/check-in-items/${encodeURIComponent(item.id)}/${action}`, body))
  return (
    <ul className="bp-items rt-findings">
      {findings.map((item) => {
        const waiting = list.busy === item.id
        const said = [nameOf?.(item.bot_id), item.created_at_ms ? relativeTime(item.created_at_ms) : null].filter(Boolean).join(' · ')
        return (
          <li key={item.id}>
            <span><b className="pv">{item.title}</b>{item.summary && <small className="pv rt-summary">{item.summary}</small>}{said && <small>{said}</small>}</span>
            <button type="button" className="bp-icon" disabled={waiting} aria-pressed={item.feedback === 'useful'} aria-label={`Useful: ${item.title}`} title="Useful: tell me about things like this"
              onClick={() => void answer(item, 'feedback', { feedback: 'useful' })}><ThumbsUp size={14} weight={item.feedback === 'useful' ? 'fill' : 'regular'} aria-hidden="true" /></button>
            <button type="button" className="bp-icon" disabled={waiting} aria-pressed={item.feedback === 'not_useful'} aria-label={`Not useful: ${item.title}`} title="Not useful: hold back things like this"
              onClick={() => void answer(item, 'feedback', { feedback: 'not_useful' })}><ThumbsDown size={14} weight={item.feedback === 'not_useful' ? 'fill' : 'regular'} aria-hidden="true" /></button>
            <button type="button" className="bp-icon" disabled={waiting} aria-label={`Dismiss ${item.title}`} title="Dismiss" onClick={() => void answer(item, 'dismiss')}><X size={12} aria-hidden="true" /></button>
          </li>
        )
      })}
    </ul>
  )
}
