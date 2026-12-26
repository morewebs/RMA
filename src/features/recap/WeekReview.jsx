import { useEffect, useId, useReducer, useRef, useState } from 'react'
import { useConsole } from '../../state/console.jsx'
import { errorCopy } from '../../error-copy.js'
import Toggle from '../../Toggle.jsx'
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

// What is kept, and taking it back. `prefs` is null until the history has
// answered: the rows hold their place, with nothing to press.
function HistorySettings({ api, prefs, failed, onRetry, onChange, target }) {
  const box = useRef(null)
  const [pending, setPending] = useState(false)
  const [said, setSaid] = useState(null)
  const cleared = said?.cleared === true

  // A search or an old Settings link asked for one of these.
  useEffect(() => {
    if (!target?.key || !prefs) return
    const row = box.current?.querySelector(`[data-stg="${CSS.escape(target.key)}"]`)
    row?.scrollIntoView({ block: 'nearest' })
    row?.querySelector(target.key === 'recap-history' ? '[role="switch"]' : 'button')?.focus({ preventScroll: true })
  }, [target, Boolean(prefs)])

  useEffect(() => {
    if (!cleared) return undefined
    const timer = setTimeout(() => setSaid(null), 2400)
    return () => clearTimeout(timer)
  }, [cleared])

  const run = async (work, done = null) => {
    if (!prefs || pending) return
    setPending(true)
    setSaid(null)
    try {
      await work(createRecapClient(api))
      setSaid(done)
      onChange()
    } catch (error) {
      setSaid({ text: errorCopy(error) })
    } finally {
      setPending(false)
    }
  }

  return (
    <div className="wr-settings" ref={box}>
      <div className="pn-row" data-stg="recap-history">
        <div>
          <div className="pn-name">Keep a weekly history</div>
          <div className="pn-detail">Counts and project folder names stay on this computer for 12 weeks. No prompts, commands or file contents.</div>
        </div>
        <div className="pn-actions">
          <span data-stg="recap-clear">
            <button type="button" className="pn-btn" disabled={!prefs || pending || cleared}
              onClick={() => run((client) => client.clear(), { cleared: true, text: 'History cleared.' })}>
              Clear history
            </button>
          </span>
          <Toggle label="Keep a weekly history" checked={prefs?.enabled === true} disabled={!prefs} pending={pending}
            onChange={() => run((client) => client.setEnabled(!prefs.enabled))} />
        </div>
      </div>
      <div className="wr-foot">
        <span role="status">{said?.text ?? (prefs?.enabled === false ? 'New turns aren’t counted.' : '')}</span>
        {failed && <button type="button" className="pn-btn" onClick={onRetry}>Try again</button>}
      </div>
    </div>
  )
}

/** `target` is a setting to land on: `{ key }`. */
export default function WeekReview({ target = null }) {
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
  // The last answer about what is kept, so a refresh does not grey the switch.
  const [answered, setAnswered] = useState(null)
  if (history && answered?.prefs !== history.prefs) setAnswered({ api, prefs: history.prefs })
  const kept = history?.prefs ?? (answered?.api === api && !current?.error ? answered.prefs : null)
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
      <HistorySettings api={api} prefs={kept} failed={Boolean(current?.error)} onRetry={refresh} onChange={refresh} target={target} />
    </section>
  )
}
