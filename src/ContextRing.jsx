// How full the conversation is, in the App's own numbers. The ring fills only
// against a limit the App reported. Without one there is no fraction to draw,
// so the count stands alone, and before the first report the ring is empty.

import './contextring.css'

function formatTokens(n) {
  if (n >= 1_000_000) {
    const m = n / 1_000_000
    return Number.isInteger(m) ? `${m}M` : `${m.toFixed(1)}M`
  }
  if (n >= 1000) return `${Math.round(n / 1000)}k`
  return String(Math.max(0, Math.round(n)))
}

function Row({ name, value }) {
  return (
    <div className="nc-ctx-row">
      <span>{name}</span>
      <span>{value}</span>
    </div>
  )
}

export default function ContextRing({ used = null, window = null }) {
  const known = Number.isFinite(used)
  const limit = window > 0 ? window : null
  const frac = known && limit ? Math.min(1, Math.max(0, used / limit)) : 0
  const pct = Math.round(frac * 100)
  const circumference = 2 * Math.PI * 8
  const label = !known ? 'Context: not reported yet'
    : limit ? `Context: ${formatTokens(used)} of ${formatTokens(limit)} tokens, ${pct}%`
      : `Context: ${formatTokens(used)} tokens`
  return (
    <div className="nc-ring-wrap" role="img" aria-label={label}>
      {known && !limit ? <span className="nc-ring-count">{formatTokens(used)}</span> : (
        <svg className="nc-ring" viewBox="0 0 20 20" width="20" height="20" aria-hidden="true">
          <circle className="nc-ring-track" cx="10" cy="10" r="8" />
          {frac > 0 && (
            <circle
              className="nc-ring-fill"
              cx="10"
              cy="10"
              r="8"
              strokeDasharray={circumference}
              strokeDashoffset={circumference * (1 - frac)}
            />
          )}
        </svg>
      )}
      <div className="nc-ctx-card">
        <div className="nc-ctx-title">Context</div>
        {known ? (
          <div className="nc-ctx-num">
            {formatTokens(used)} <span>{limit ? `/ ${formatTokens(limit)} ` : ''}tokens</span>
          </div>
        ) : <Row name="Used" value="not reported yet" />}
        {known && limit && <>
          <div className="nc-ctx-bar">
            <span style={{ width: `${pct}%` }} />
          </div>
          <Row name="Used" value={`${pct}%`} />
          <Row name="Remaining" value={formatTokens(Math.max(0, limit - used))} />
        </>}
        {known && !limit && <Row name="Limit" value="not reported" />}
      </div>
    </div>
  )
}
