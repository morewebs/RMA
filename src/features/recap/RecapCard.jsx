import { useState } from 'react'
import { useEscLayer } from '../../esc-layer.js'
import { t } from '../../i18n/index.js'
import { addDays, weekRangeLabel } from '../../recap-summary.js'
import { recapReadout } from './client.js'
import { weekReviewRequest } from './open.js'
import SharePanel from './SharePanel.jsx'
import './recap.css'

function Entries({ items, className }) {
  return (
    <dl className={className}>
      {items.map(([label, value]) => (
        <div key={label} className="wr-entry">
          <dt>{label}</dt>
          <dd className={label === t('Top project') ? 'pv' : undefined}>{value}</dd>
        </div>
      ))}
    </dl>
  )
}

/** The week as a card in the corner: the numbers on one face, sharing on the other. */
export default function RecapCard({ summary, weekStart, hideProjects: hidden, onHideProjects, onDone }) {
  const [sharing, setSharing] = useState(false)
  const [hideProjects, setHideProjects] = useState(hidden)
  useEscLayer(true, onDone)
  const { counts, details } = summary ? recapReadout(summary, false) : { counts: [], details: [] }

  async function hide(next) {
    await onHideProjects(next)
    setHideProjects(next)
  }

  function seeAll() {
    onDone()
    weekReviewRequest.open()
  }

  return (
    <section className="wr-card" aria-label={t('Week in review')}>
      <header className="wr-head">
        <h2 className="wr-card-title">{t('Week in review')}</h2>
        <button type="button" className="wr-card-range" onClick={seeAll}>{weekRangeLabel({ weekStart, weekEnd: addDays(weekStart, 6) })}</button>
      </header>
      {/* Both faces share one cell, so turning the card over never resizes it. */}
      <div className="wr-faces">
        <div className="wr-face" data-off={sharing || undefined}>
          {summary ? (
            <>
              <Entries className="wr-counts" items={counts} />
              <Entries className="wr-details" items={details} />
            </>
          ) : (
            <p className="wr-card-empty">{t('No activity last week. RMA counts your Apps’ turns as they happen. Check back next Monday.')}</p>
          )}
          <div className="wr-card-actions">
            {summary && <button type="button" className="pn-btn on" onClick={() => setSharing(true)}>{t('Share image')}</button>}
            <button type="button" className="pn-btn" onClick={onDone}>{t('Done')}</button>
          </div>
        </div>
        {summary && (
          <div className="wr-face wr-face-share" data-off={!sharing || undefined}>
            <SharePanel summary={summary} hideProjects={hideProjects} onHideProjects={hide} onBack={() => setSharing(false)} />
          </div>
        )}
      </div>
    </section>
  )
}
