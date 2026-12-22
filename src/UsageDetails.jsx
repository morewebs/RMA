import { useEffect, useState } from 'react'
import { formatResetCountdown, quotaTone } from './acp-manager.js'
import { accountUsage, usageView } from './app-usage.js'
import { ageLabel, codexResetsLabel, isWeekly, weeklyResetLabel } from './usage-plan.js'
import { t } from './i18n/index.js'
import './app-usage.css'

// Both consumers are keyed by machine. Fetch once for the whole list, including
// managed sign-ins, rather than making a request for every account row.
export function useAppUsage(apiFor, target, { enabled = true, open = true, revision = 0, chat } = {}) {
  const [rows, setRows] = useState(null)
  const [busy, setBusy] = useState(false)
  const [reload, refresh] = useState(0)
  const [now, setNow] = useState(Date.now)
  useEffect(() => {
    if (!enabled) return
    const controller = new AbortController()
    const { signal } = controller
    let pending = false
    async function load() {
      if (pending || document.hidden) return
      pending = true
      setBusy(true)
      try {
        const data = await apiFor(target).call('GET', '/app-usage', null, { signal, timeoutMs: 20000 })
        if (!signal.aborted) {
          setNow(Date.now())
          setRows(Array.isArray(data?.accounts) ? data.accounts : false)
        }
      } catch {
        if (!signal.aborted) setRows(false)
      } finally {
        pending = false
        if (!signal.aborted) setBusy(false)
      }
    }
    load()
    const timer = setInterval(load, open ? 60000 : 300000)
    const clock = setInterval(() => setNow(Date.now()), 15000)
    document.addEventListener('visibilitychange', load)
    return () => {
      controller.abort()
      clearInterval(timer)
      clearInterval(clock)
      document.removeEventListener('visibilitychange', load)
    }
  }, [apiFor, target, enabled, revision, reload, open])
  return {
    ...usageView(rows || [], chat, now), now, busy,
    loading: rows === null, failed: rows === false, refresh: () => refresh(n => n + 1),
  }
}

export function UsagePlan({ account }) {
  if (!account?.plan && account?.credits == null) return null
  return <span className="manager-plan">
    {account.plan && <span className="usage-plan">{account.plan}</span>}
    {account.credits != null && <span>{account.credits} {account.credits === 1 ? 'credit' : 'credits'}</span>}
  </span>
}

export function ManagerUsage({ usage, app, accountId }) {
  const account = accountUsage(usage.accounts, app, accountId)
  return (
    <div className="manager-usage" aria-busy={usage.busy}>
      {usage.loading ? <small>Checking limits…</small> : !account ?
        <small>Usage unavailable</small> : <UsageDetails account={account} now={usage.now} full />}
    </div>
  )
}

// Weekly windows name the day; shorter ones count down.
function resetLabel(w, now) {
  if (w.resetReady) return t('Reset ready')
  return isWeekly(w.label) ? weeklyResetLabel(w.reset) : formatResetCountdown(w.reset, now)
}

export function UsageDetails({ account, now, full = false, aged = true }) {
  const { windows, credits, weeklyMissing, status } = account
  const age = aged ? ageLabel(account.updated_at, now) : null
  // Sent only by a background service that asks Codex about its free resets.
  const resets = account.app === 'codex' && (account.resets !== undefined || account.resets_checked !== undefined)
  const throttled = status === 'rate_limited'
  if (!windows.length && credits == null && !resets) {
    return <small>{throttled ? 'Anthropic is temporarily limiting usage checks. RMA will retry automatically.' : 'Limits unavailable'}</small>
  }
  return (
    <>
      {throttled && <p className="usage-status"><small>Last reported limits. Anthropic is temporarily limiting updates.</small></p>}
      <div className="usage-details">
        {windows.map((w, i) => <div key={i} className="usage-window">
          <div>{w.label}<b data-tone={quotaTone(w.left)}>{w.left}% left</b></div>
          {full && <meter aria-label={`${w.label} remaining`} min="0" max="100" value={w.left} data-tone={quotaTone(w.left)} />}
          {w.reset != null && <small title={new Date(w.reset).toLocaleString()}>{resetLabel(w, now)}</small>}
        </div>)}
        {weeklyMissing && <div className="usage-balance">Weekly limit<small>Unavailable</small></div>}
        {!full && credits != null && <div className="usage-balance">Credits<b>{credits}</b></div>}
        {resets && <div className="usage-balance">{t('Free resets')}<b>{codexResetsLabel(account.resets, { checked: account.resets_checked !== false })}</b></div>}
      </div>
      {age && <small className="usage-updated">{age}</small>}
    </>
  )
}
