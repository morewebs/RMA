import { useEffect, useId, useReducer, useState } from 'react'
import { useConsole } from '../../state/console.jsx'
import { errorCopy } from '../../error-copy.js'
import { openPopup } from '../../popups.js'
import { addDays, previousWeekStart, summarize, weekRangeLabel } from '../../recap-summary.js'
import { createRecapClient, recapReadout } from './client.js'
import './recap.css'

const EMPTY = { counts: [], details: [] }
// Holds a reserved line open at exactly the height of a filled one.
const BLANK = '\u00a0'

function Readout({ items, slots, className }) {
  return (
    <dl className={className}>
      {items.map(([label, value]) => (
        <div key={label} className="wr-entry">
          <dt>{label}</dt>
          <dd className={label === 'Top project' ? 'pv' : undefined}>{value}</dd>
        </div>
      ))}
      {Array.from({ length: slots - items.length }, (_, n) => (
        <div className="wr-entry wr-space" key={n} aria-hidden="true">
          <dt>{BLANK}</dt>
          <dd>{BLANK}</dd>
        </div>
      ))}
    </dl>
  )
}

export default function WeekReview() {
  const { api } = useConsole()
  const id = useId()
  const [request, refresh] = useReducer((n) => n + 1, 0)
  const [result, setResult] = useState(null)
  const current = result?.api === api && result.request === request ? result : null
  const weekStart = current?.weekStart ?? previousWeekStart(new Date())

  useEffect(() => {
    if (!api?.ready) return undefined
    const controller = new AbortController()
    const start = previousWeekStart(new Date())
    createRecapClient(api).history(+start / 1000, controller.signal).then(
      (history) => {
        if (!controller.signal.aborted) setResult({ api, request, history, weekStart: start })
      },
      (error) => {
        if (!controller.signal.aborted) setResult({ api, request, error, weekStart: start })
      },
    )
    return () => controller.abort()
  }, [api, request])

  useEffect(() => {
    function visible() {
      if (document.visibilityState === 'visible') refresh()
    }
    document.addEventListener('visibilitychange', visible)
    return () => document.removeEventListener('visibilitychange', visible)
  }, [])

  const history = current?.history
  const summary = history ? summarize(history, weekStart) : null
  const { counts, details } = summary ? recapReadout(summary, history.prefs.hide_projects) : EMPTY
  const status = !api?.ready
    ? 'Connect to this computer to view weekly history.'
    : current?.error
      ? errorCopy(current.error)
      : !history
        ? 'Loading weekly history'
        : !summary
          ? 'No activity last week.'
          : ''

  return (
    <section className="wr-recap" aria-labelledby={id}>
      <header className="wr-head">
        <h2 className="pn-section" id={id}>Week in review</h2>
        <span className="wr-range">{weekRangeLabel({ weekStart, weekEnd: addDays(weekStart, 6) })}</span>
      </header>
      <div className="wr-body" aria-busy={Boolean(api?.ready && !current)}>
        <Readout className="wr-counts" slots={5} items={counts} />
        <Readout className="wr-details" slots={6} items={details} />
        {status && <p className="wr-message" role="status">{status}</p>}
      </div>
      <div className="wr-foot">
        {history?.prefs.enabled === false && (
          <span>
            History is off. New turns aren’t counted.{' '}
            <button type="button" className="pn-btn" onClick={() => openPopup('settings', { section: 'recap', key: 'recap-history' })}>
              Settings
            </button>
          </span>
        )}
        {current?.error && <button type="button" className="pn-btn" onClick={refresh}>Try again</button>}
      </div>
    </section>
  )
}
