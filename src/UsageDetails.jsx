import { useCallback, useEffect, useRef, useState } from 'react'
import { ArrowsClockwise } from '@phosphor-icons/react'
import { formatResetCountdown, quotaTone } from './acp-manager.js'
import { accountUsage, checkedWords, unreachedRows, usageDelay, usageTrouble, usageView } from './app-usage.js'
import './app-usage.css'

// So that a click is seen to have done something, also when the answer is quick.
const SPIN_AT_LEAST = 500

// Every consumer is keyed by machine. Fetch once for the whole list, including
// managed sign-ins, rather than making a request for every account row.
export function useAppUsage(apiFor, target, { enabled = true, open = true, revision = 0, chat } = {}) {
  const [rows, setRows] = useState(null)
  const [busy, setBusy] = useState(false)
  const [refreshing, setRefreshing] = useState(false)
  const [now, setNow] = useState(Date.now)
  const check = useRef(null)
  const latest = useRef(null)
  useEffect(() => {
    if (!enabled) return undefined
    const controller = new AbortController()
    const { signal } = controller
    let running = null
    let timer = null
    async function read(refresh) {
      setBusy(true)
      let next
      try {
        const path = refresh ? '/app-usage?refresh=true' : '/app-usage'
        const data = await apiFor(target).call('GET', path, null, { signal, timeoutMs: 25000 })
        next = Array.isArray(data?.accounts) ? data.accounts : unreachedRows(latest.current)
      } catch {
        next = unreachedRows(latest.current)
      }
      if (signal.aborted) return
      latest.current = next
      setNow(Date.now())
      setRows(next)
      setBusy(false)
    }
    // One at a time. A person who asks during a check gets one of their own after it.
    async function load(refresh = false) {
      if (running && !refresh) return running
      if (document.hidden && !refresh) return undefined
      clearTimeout(timer)
      const mine = (running ?? Promise.resolve()).then(() => (signal.aborted ? undefined : read(refresh)))
      running = mine
      await mine
      if (running !== mine || signal.aborted) return undefined
      running = null
      timer = setTimeout(load, usageDelay(latest.current, open))
      return undefined
    }
    const wake = () => { void load() }
    const reconnected = () => { void load(true) }
    check.current = load
    void load()
    const clock = setInterval(() => setNow(Date.now()), 15000)
    document.addEventListener('visibilitychange', wake)
    window.addEventListener('online', reconnected)
    return () => {
      controller.abort()
      check.current = null
      clearTimeout(timer)
      clearInterval(clock)
      document.removeEventListener('visibilitychange', wake)
      window.removeEventListener('online', reconnected)
    }
  }, [apiFor, target, enabled, revision, open])
  const refresh = useCallback(async () => {
    if (!check.current) return
    setRefreshing(true)
    await Promise.all([check.current(true), new Promise((done) => setTimeout(done, SPIN_AT_LEAST))])
    setRefreshing(false)
  }, [])
  return {
    ...usageView(rows || [], chat, now), now, busy, refreshing,
    loading: rows === null, failed: rows === false, refresh,
  }
}

/** Refresh, and how old what it would renew is. `app` narrows that to one App. */
export function UsageRefresh({ usage, app = null, className }) {
  const times = usage.accounts.filter((row) => (!app || row.app === app) && Number.isFinite(row.checked_at)).map((row) => row.checked_at)
  const checked = checkedWords(times.length ? Math.min(...times) : null, usage.now)
  const said = usage.refreshing ? 'Checking…' : checked && `Updated ${checked}`
  return (
    <span className="usage-refresh">
      {said && <small role={usage.refreshing ? 'status' : undefined}>{said}</small>}
      <button type="button" className={className} aria-label="Refresh limits" title="Refresh limits"
        aria-disabled={usage.refreshing || undefined} onClick={usage.refreshing ? undefined : usage.refresh}>
        <ArrowsClockwise size={16} className={usage.refreshing ? 'usage-spin' : undefined} aria-hidden="true" />
      </button>
    </span>
  )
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
        <small>{usage.failed ? 'Couldn’t reach this computer. RMA will try again.' : 'Limits unavailable'}</small> : <UsageDetails account={account} now={usage.now} full />}
    </div>
  )
}

export function UsageDetails({ account, now, full = false }) {
  const { windows, credits, weeklyMissing } = account
  const trouble = usageTrouble(account, now)
  if (!windows.length && credits == null) return <small>{trouble ?? 'Limits unavailable'}</small>
  return (
    <>
      {trouble && <p className="usage-status"><small>{trouble}</small></p>}
      <div className="usage-details">
        {windows.map((w, i) => <div key={i} className="usage-window">
          <div>{w.label}<b data-tone={quotaTone(w.left)}>{w.left}% left</b></div>
          {full && <meter aria-label={`${w.label} remaining`} min="0" max="100" value={w.left} data-tone={quotaTone(w.left)} />}
          {w.reset != null && <small title={new Date(w.reset).toLocaleString()}>{formatResetCountdown(w.reset, now)}</small>}
        </div>)}
        {weeklyMissing && <div className="usage-balance">Weekly limit<small>Unavailable</small></div>}
        {!full && credits != null && <div className="usage-balance">Credits<b>{credits}</b></div>}
      </div>
    </>
  )
}
