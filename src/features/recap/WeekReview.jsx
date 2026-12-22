import { useEffect, useId, useMemo, useReducer, useRef, useState } from 'react'
import { useConsole } from '../../state/console.jsx'
import { errorCopy } from '../../error-copy.js'
import { openPopup } from '../../popups.js'
import { t } from '../../i18n/index.js'
import { useLanguage } from '../../i18n/react.jsx'
import { addDays, previousWeekStart, summarize, weekRangeLabel } from '../../recap-summary.js'
import { createRecapClient, recapReadout } from './client.js'
import { ShareDialog } from './SharePanel.jsx'
import { weekReviewRequest } from './open.js'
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
          <dd className={label === t('Top project') ? 'pv' : undefined}>{value}</dd>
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
  const { lang } = useLanguage()
  const id = useId()
  const [request, refresh] = useReducer((n) => n + 1, 0)
  const [result, setResult] = useState(null)
  const [sharing, setSharing] = useState(false)
  const heading = useRef(null)

  useEffect(() => {
    const reveal = () => {
      if (!weekReviewRequest.take()) return
      heading.current?.scrollIntoView({ block: 'nearest' })
      heading.current?.focus()
    }
    reveal()
    return weekReviewRequest.on(reveal)
  }, [])
  // What is on screen stays while it is read again, so nothing blanks and an
  // open share dialog stays open.
  const current = result?.api === api ? result : null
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
  // Held across renders: the share picture is drawn again only when the week changes.
  const summary = useMemo(() => (history ? summarize(history, weekStart) : null), [history, lang])
  const { counts, details } = summary ? recapReadout(summary, false) : EMPTY
  const status = !api?.ready
    ? t('Connect to this computer to view weekly history.')
    : current?.error
      ? errorCopy(current.error)
      : !history
        ? t('Loading weekly history')
        : !summary
          ? t('No activity last week. RMA counts your Apps’ turns as they happen. Check back next Monday.')
          : ''

  async function hideProjects(hide) {
    const prefs = await createRecapClient(api).setHideProjects(hide)
    setResult((last) => (last?.history ? { ...last, history: { ...last.history, prefs } } : last))
  }

  return (
    <section className="wr-recap" aria-labelledby={id}>
      <header className="wr-head">
        <h2 className="pn-section" id={id} ref={heading} tabIndex={-1}>{t('Week in review')}</h2>
        <span className="wr-range">{weekRangeLabel({ weekStart, weekEnd: addDays(weekStart, 6) })}</span>
      </header>
      <div className="wr-body" aria-busy={Boolean(api?.ready && current?.request !== request)}>
        <Readout className="wr-counts" slots={5} items={counts} />
        <Readout className="wr-details" slots={6} items={details} />
        {status && <p className="wr-message" role="status">{status}</p>}
      </div>
      <div className="wr-foot">
        {history?.prefs.enabled === false && (
          <span>
            {t('History is off, so new turns aren’t counted.')}{' '}
            <button type="button" className="pn-btn" onClick={() => openPopup('settings', { section: 'recap', key: 'recap-history' })}>
              {t('Turn it on')}
            </button>
          </span>
        )}
        {current?.error && <button type="button" className="pn-btn" onClick={refresh}>{t('Try again')}</button>}
        {summary && <button type="button" className="pn-btn wr-share-open" aria-haspopup="dialog" onClick={() => setSharing(true)}>{t('Share image')}</button>}
      </div>
      {sharing && summary && (
        <ShareDialog summary={summary} hideProjects={history.prefs.hide_projects} onHideProjects={hideProjects} onClose={() => setSharing(false)} />
      )}
    </section>
  )
}
