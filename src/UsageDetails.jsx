import { useCallback, useEffect, useRef, useState } from 'react'
import { ArrowsClockwise } from '@phosphor-icons/react'
import { quotaTone } from './acp-manager.js'
import { accountUsage, checkedWords, readAt, resetWait, unreachedRows, usageDelay, usageTrouble, usageView } from './app-usage.js'
import './app-usage.css'

// So that a click is seen to have done something, also when the answer is quick.
const SPIN_AT_LEAST = 500

// The last limits of each machine, for a page that is left and opened again.
const lastRows = new Map()

// Every consumer is keyed by machine. Fetch once for the whole list, including
// managed sign-ins, rather than making a request for every account row.
export function useAppUsage(apiFor, target, { enabled = true, open = true, revision = 0, chat, keep = false } = {}) {
  const [rows, setRows] = useState(() => (keep && lastRows.get(target)) || null)
  const [busy, setBusy] = useState(false)
  const [refreshing, setRefreshing] = useState(false)
  const [now, setNow] = useState(Date.now)
  const check = useRef(null)
  const latest = useRef(null)
  const asked = useRef(target)
  useEffect(() => {
    // Another computer's limits say nothing about this one.
    if (asked.current !== target) {
      asked.current = target
      latest.current = null
      setRows(null)
    }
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
      if (keep && next) lastRows.set(target, next)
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
  }, [apiFor, target, enabled, revision, open, keep])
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
  const checked = checkedWords(readAt(app ? usage.accounts.filter((row) => row.app === app) : usage.accounts), usage.now)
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
        <small>{usage.failed ? 'Couldn’t reach this computer. RMA will try again.' : 'Limits unavailable'}</small> : <UsageDetails account={account} now={usage.now} />}
    </div>
  )
}

const AT = { weekday: 'long', day: 'numeric', month: 'long', hour: 'numeric', minute: '2-digit' }
const exactReset = (reset) => new Date(reset).toLocaleString(undefined, AT)

function LimitRow({ limit, now, words }) {
  const tone = quotaTone(limit.left)
  return (
    <li className="usage-limit">
      <span className="usage-limit-name" title={limit.name}>{limit.name}</span>
      <span className="usage-bar" aria-hidden="true"><span data-tone={tone} style={{ width: `${limit.left}%` }} /></span>
      <b data-tone={tone}>{limit.left}%{words ? ' left' : <span className="usage-sr"> left</span>}</b>
      {limit.reset != null && (
        <button type="button" className="usage-reset" data-exact={exactReset(limit.reset)}
          aria-label={`Resets in ${resetWait(limit.reset, now)}, ${exactReset(limit.reset)}`}>
          {words && 'Resets in '}{resetWait(limit.reset, now)}
        </button>
      )}
    </li>
  )
}

/** Whether an account's limits fit beside its name: one set of two at most. */
export const limitsFitRow = (account) => !account || (account.groups.length <= 1 && account.windows.length <= 2)

/**
 * The limits of one account at the end of its row, a shorter one before a
 * longer one. Empty before the answer is there. In a narrow window it is a line
 * of its own, which stays when there are no limits, so that no row moves.
 */
export function RowLimits({ usage, account }) {
  const windows = account?.windows ?? []
  return (
    <ul className="run-limits" aria-label="Limits" aria-hidden={!windows.length || undefined}
      data-none={(!windows.length && !usage.loading) || undefined}>
      {windows.map((limit, i) => {
        const tone = quotaTone(limit.left)
        const last = windows.length === 1 ? !/^\d+h$/.test(limit.period ?? '') : i === 1
        return (
          <li key={`${limit.period}:${i}`} data-last={last || undefined}
            title={limit.reset == null ? undefined : `Resets ${exactReset(limit.reset)}`}>
            <span>{limit.name}</span>
            <b data-tone={tone}>{limit.left}% left</b>
            {limit.reset != null && <span className="run-limit-reset"><span className="usage-sr">Resets in </span>{resetWait(limit.reset, usage.now)}</span>}
            <span className="usage-bar" aria-hidden="true"><span data-tone={tone} style={{ width: `${limit.left}%` }} /></span>
          </li>
        )
      })}
    </ul>
  )
}

/**
 * The limits of one account, in columns. `words` spells out "left" and
 * "Resets in" where nothing above the columns says so, and says why old
 * limits are old.
 */
export function UsageDetails({ account, now, words = true, credits = false }) {
  const { windows, groups, weeklyMissing } = account
  const balance = credits ? account.credits : null
  const trouble = usageTrouble(account, now)
  if (!windows.length && account.credits == null) return <small>{trouble ?? 'Limits unavailable'}</small>
  return (
    <>
      {trouble && words && <p className="usage-status"><small>{trouble}</small></p>}
      <div className="usage-details" data-words={words || undefined}>
        {groups.map((group) => (
          <div key={group.name ?? ''} role="group" aria-label={group.name ?? 'Limits'}>
            {groups.length > 1 && group.name && <p className="usage-group" aria-hidden="true">{group.name}</p>}
            <ul>{group.windows.map((w, i) => <LimitRow key={`${w.period}:${i}`} limit={w} now={now} words={words} />)}</ul>
          </div>
        ))}
        {weeklyMissing && <p className="usage-limit usage-limit-missing"><span className="usage-limit-name">Week</span><small>Not reported</small></p>}
        {balance != null && <p className="usage-limit"><span className="usage-limit-name">Credits</span><b className="usage-credits">{balance}</b></p>}
      </div>
    </>
  )
}
