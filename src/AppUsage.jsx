import { useId, useRef, useState } from 'react'
import { ChartLineUp, CaretLeft, CaretRight, ClockCountdown } from '@phosphor-icons/react'
import { usePhoneLayout } from './phone-layout.js'
import { useBack } from './use-back.js'
import { useConsole } from './state/console.jsx'
import { useDialog } from './dialog-focus.js'
import { HarnessMark } from './brand-marks.jsx'
import MotionFold from './MotionFold.jsx'
import { harnessName } from './harness-names.js'
import { quotaTone } from './acp-manager.js'
import { NO_ACCOUNT_LIMITS, accountSupport } from './app-accounts.js'
import { resetWait, troubleNote, usageTrouble } from './app-usage.js'
import { UsageDetails, UsageRefresh, useAppUsage } from './UsageDetails.jsx'
import { useDeviceCapabilities } from './use-app-accounts.js'
import './app-usage.css'

export default function AppUsage({ chat, onMetrics }) {
  const { apiFor, capabilities, capabilitiesFor, lastCapabilities, machineId, thisDevice } = useConsole()
  const target = chat?.executor && chat.executor !== thisDevice ? chat.executor : null
  // The machine the chat runs on says it, not this one. Only an account asks.
  const caps = useDeviceCapabilities({
    capabilities, capabilitiesFor, lastCapabilities, deviceId: chat?.appAccountId ? target : null,
  })
  const support = accountSupport(caps?.harnesses?.find((app) => app.id === chat?.harness))
  const unreported = Boolean(chat?.appAccountId && support.supported && !support.usage)
  return <UsageButton key={target ?? machineId ?? 'local'} apiFor={apiFor} target={target} chat={chat} unreported={unreported} onMetrics={onMetrics} />
}

// A long label says who by itself: the mark beside it is the App.
const LONG_LABEL = 14

/** What a closed account still says: the limit it will meet first. */
function Tightest({ limit, several, now }) {
  if (!limit) return <span className="usage-aside">Limits unavailable</span>
  return <>
    <span className="usage-aside">{limit.name}{several && limit.group && <span className="usage-sr"> for {limit.group}</span>}</span>
    <b data-tone={quotaTone(limit.left)}>{limit.left}%<span className="usage-sr"> left</span></b>
    {limit.reset != null && <span className="usage-reset"><span className="usage-sr">, resets in </span>{resetWait(limit.reset, now)}</span>}
  </>
}

function UsageAccount({ account, only, now }) {
  const details = useId()
  const [expanded, setExpanded] = useState(account.active || only)
  const name = `${harnessName(account.app)}${account.label ? ` · ${account.label}` : ''}`
  const { tightest } = account
  const several = account.groups.length > 1
  const trouble = usageTrouble(account, now)
  const note = account.windows.length ? troubleNote(account, now) : null
  const about = [name, !expanded && several && tightest?.group && `${tightest.group}: ${tightest.name.toLowerCase()}`, trouble]
  return (
    <section>
      <button type="button" className="usage-identity" aria-expanded={expanded} aria-controls={details}
        title={about.filter(Boolean).join('\n')} onClick={() => setExpanded(value => !value)}>
        <span className="usage-mark" aria-hidden="true"><HarnessMark harness={account.app} size={16} /></span>
        <span className="usage-name"><strong>{account.label?.length > LONG_LABEL
          ? <><span className="usage-sr">{harnessName(account.app)} </span>{account.label}</> : name}</strong><CaretRight size={11} aria-hidden="true" />
          {note && !expanded && <ClockCountdown size={13} role="img" aria-label={note} />}</span>
        {expanded
          ? <span className="usage-aside usage-about">{note ?? <span className="usage-plan">{account.plan}</span>}</span>
          : <Tightest limit={tightest} several={several} now={now} />}
      </button>
      <MotionFold id={details} open={expanded}>
        <UsageDetails account={account} now={now} words={false} credits />
      </MotionFold>
    </section>
  )
}

function LimitArc({ path, left }) {
  return (
    <g stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" data-tone={quotaTone(left ?? 100)}>
      <path d={path} opacity={left === 0 ? .6 : .28} />
      {left > 0 && <path d={path} pathLength="100" strokeDasharray={`${left} 100`} />}
    </g>
  )
}

function UsageButton({ apiFor, target, chat, unreported, onMetrics }) {
  const phone = usePhoneLayout()
  const id = useId()
  const trigger = useRef(null)
  const [open, setOpen] = useState(false)
  const [opening, resetAccounts] = useState(0)
  const panelRef = useRef(null)
  const close = () => panelRef.current?.hidePopover()
  useBack(open, close)
  useDialog(panelRef, close, { open })
  const usage = useAppUsage(apiFor, target, { open, chat })
  const { accounts, ring, ringLabel: label, now, busy, loading, failed } = usage
  return <>
    <button ref={trigger} type="button" className="sb-foot-shortcut usage-trigger"
      aria-label={label} title={label} aria-expanded={open} aria-haspopup="dialog" popoverTarget={id}>
      <svg width="24" height="24" viewBox="0 0 24 24" fill="none" aria-hidden="true">
        <LimitArc path="M2.32 9.5 A10 10 0 0 1 21.68 9.5" left={ring.fiveHour} />
        <LimitArc path="M2.32 14.5 A10 10 0 0 0 21.68 14.5" left={ring.weekly} />
        <rect x="8.5" y="8.5" width="7" height="7" rx="1.5" transform="rotate(45 12 12)" fill="currentColor" opacity=".55" />
      </svg>
    </button>
    <div ref={panelRef} tabIndex={-1} id={id} popover="auto" className="usage-panel" role="dialog" aria-label="App usage"
      data-fullscreen={phone || undefined}
      onBeforeToggle={event => {
        if (event.newState !== 'open') return
        resetAccounts(n => n + 1)
        event.currentTarget.scrollTop = 0
        const rect = trigger.current.getBoundingClientRect()
        event.currentTarget.style.setProperty('--usage-bottom', `${window.innerHeight - rect.top + 6}px`)
        event.currentTarget.style.setProperty('--usage-left', `${Math.max(8, Math.min(rect.left, window.innerWidth - 344))}px`)
      }}
      onToggle={event => setOpen(event.newState === 'open')}>
      <header>
        {phone && <button type="button" aria-label="Back" onClick={close}><CaretLeft size={20} /></button>}
        App usage
        <UsageRefresh usage={usage} />
        {accounts.length > 0 && <div className="usage-columns" aria-hidden="true"><span>Left</span><span>Resets in</span></div>}
      </header>
      <div className="usage-list" aria-busy={busy} key={`${opening}:${chat?.id}:${chat?.harness}:${chat?.appAccountId}`}>
        {unreported && <p className="usage-status"><small>{NO_ACCOUNT_LIMITS}</small></p>}
        {loading ? 'Checking limits…' : failed ? 'Couldn’t reach this computer. RMA will try again.' :
          !accounts.length ? 'Connect Codex, Claude Code, Grok Build or Antigravity to see usage.' :
          accounts.map(account => <UsageAccount key={`${account.app}:${account.id}`} account={account} only={accounts.length === 1} now={now} />)}
      </div>
      <footer>
        <button type="button" className="usage-metrics" aria-haspopup="dialog" onClick={() => {
          close()
          onMetrics()
        }}>
          <ChartLineUp size={16} /> View metrics <CaretRight size={14} />
        </button>
      </footer>
    </div>
  </>
}
