// Consolidated per-App-Account quota & reset-countdown bar. Displays remaining
// capacity, window label, reset timer, and calm low-quota thresholds without
// ever auto-hopping across personal accounts.

import { useEffect, useMemo, useState } from 'react'
import { Clock, Gauge, Warning } from '@phosphor-icons/react'
import { HarnessMark } from './brand-marks.jsx'
import { harnessLabel } from './harness-names.js'
import { QUOTA_WARNING_PCT, summarizeQuotas } from './acp-manager.js'
import './overhaul-panels.css'

export default function QuotaBar({
  quotas = [],
  compact = false,
  now = null,
  onSwitchAccount = null,
}) {
  const [tick, setTick] = useState(() => Date.now())

  useEffect(() => {
    if (now != null) return undefined
    const timer = setInterval(() => setTick(Date.now()), 60_000)
    return () => clearInterval(timer)
  }, [now])

  const referenceNow = now ?? tick
  const summary = useMemo(() => summarizeQuotas(quotas, referenceNow), [quotas, referenceNow])

  if (summary.items.length === 0) {
    return (
      <section className={`op-quota${compact ? ' is-compact' : ''}`} aria-label="App account quotas">
        <div className="op-quota-head">
          <span className="op-quota-title">
            <Gauge size={14} aria-hidden="true" />
            App account capacity
          </span>
          <span className="op-hint">No quota windows reported yet.</span>
        </div>
      </section>
    )
  }

  return (
    <section className={`op-quota${compact ? ' is-compact' : ''}`} aria-label="App account quotas">
      <div className="op-quota-head">
        <span className="op-quota-title">
          <Gauge size={14} aria-hidden="true" />
          App account capacity
        </span>
        <span className="op-stat">
          {summary.items.length} {summary.items.length === 1 ? 'window' : 'windows'}
          {summary.lowestRemainingPct != null ? ` - lowest ${summary.lowestRemainingPct}% left` : ''}
        </span>
      </div>

      {summary.attentionCount > 0 && (
        <div className="op-notice" role="status">
          <Warning size={14} aria-hidden="true" />
          <span>
            {summary.attentionCount}{' '}
            {summary.attentionCount === 1 ? 'account is' : 'accounts are'} at or below{' '}
            {QUOTA_WARNING_PCT}% remaining capacity. Switch accounts manually when you want to
            continue on another account - OpenRemote never auto-hops between personal accounts.
          </span>
        </div>
      )}

      <ul className="op-quota-list">
        {summary.items.map((item) => {
          const displayApp = item.appName || harnessLabel(item.appId)
          return (
            <li key={item.id} className={`op-quota-row is-${item.tone}`}>
              <div className="op-quota-top">
                <div className="op-quota-identity">
                  <HarnessMark harness={item.appId} size={14} />
                  <span className="op-quota-app">{displayApp}</span>
                  <span className="op-chip pv">{item.accountLabel}</span>
                  <span className="op-chip">{item.windowLabel}</span>
                </div>

                <div className="op-quota-metrics">
                  <span className={`op-quota-pct is-${item.tone}`}>
                    {item.remainingPct}% left
                  </span>
                  <span className="op-quota-reset">
                    <Clock size={11} aria-hidden="true" />
                    {item.resetLabel}
                  </span>
                  {item.needsAttention && typeof onSwitchAccount === 'function' && (
                    <button
                      type="button"
                      className="op-btn op-btn--xs"
                      onClick={() => onSwitchAccount(item)}
                    >
                      Switch account
                    </button>
                  )}
                </div>
              </div>

              <div
                className="op-quota-track"
                role="progressbar"
                aria-label={`${displayApp} ${item.accountLabel} remaining capacity`}
                aria-valuenow={item.remainingPct}
                aria-valuemin={0}
                aria-valuemax={100}
              >
                <div
                  className={`op-quota-fill is-${item.tone}`}
                  style={{ width: `${item.remainingPct}%` }}
                />
              </div>

              {item.note && !compact && <p className="op-hint pv">{item.note}</p>}
            </li>
          )
        })}
      </ul>
    </section>
  )
}
