import { useId, useRef, useState } from 'react'
import { ArrowClockwise, ChartLineUp, CaretLeft, CaretRight } from '@phosphor-icons/react'
import { usePhoneLayout } from './phone-layout.js'
import { useBack } from './use-back.js'
import { useConsole } from './state/console.jsx'
import { useDialog } from './dialog-focus.js'
import { HarnessMark } from './brand-marks.jsx'
import MotionFold from './MotionFold.jsx'
import { harnessName } from './harness-names.js'
import { quotaTone } from './acp-manager.js'
import { NO_ACCOUNT_LIMITS, accountSupport } from './app-accounts.js'
import { UsageDetails, useAppUsage } from './UsageDetails.jsx'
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

function UsageAccount({ account, now }) {
  const details = useId()
  const [expanded, setExpanded] = useState(account.active)
  return (
    <section>
      <button type="button" className="usage-identity" aria-expanded={expanded} aria-controls={details}
        onClick={() => setExpanded(value => !value)}>
        <span aria-hidden="true" style={{ display: 'flex' }}><HarnessMark harness={account.app} size={16} /></span>
        <strong>{harnessName(account.app)}{account.label && ` · ${account.label}`}</strong>
        <span className="usage-plan">{account.plan}</span>
        <CaretRight size={13} aria-hidden="true" />
      </button>
      <MotionFold id={details} open={expanded}>
        <UsageDetails account={account} now={now} />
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
  const { accounts, ring, now, busy, refresh, loading, failed } = useAppUsage(apiFor, target, { open, chat })
  const describe = left => left == null ? 'unavailable' : `${left}% left`
  const label = `App usage: 5-hour limit ${describe(ring.fiveHour)}, weekly limit ${describe(ring.weekly)}`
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
        event.currentTarget.style.setProperty('--usage-left', `${Math.max(8, Math.min(rect.left, window.innerWidth - 316))}px`)
      }}
      onToggle={event => setOpen(event.newState === 'open')}>
      <header>
        {phone && <button type="button" aria-label="Back" onClick={close}><CaretLeft size={20} /></button>}
        App usage
        <button type="button" aria-label="Refresh usage" title="Refresh usage" disabled={busy}
          onClick={refresh}><ArrowClockwise size={16} /></button>
      </header>
      <div className="usage-list" aria-busy={busy} key={`${opening}:${chat?.id}:${chat?.harness}:${chat?.appAccountId}`}>
        {unreported && <p className="usage-status"><small>{NO_ACCOUNT_LIMITS}</small></p>}
        {loading ? 'Checking limits…' : failed ? 'Usage unavailable. Try refreshing.' :
          !accounts.length ? 'Connect Codex, Claude Code or Grok to see usage.' :
          accounts.map(account => <UsageAccount key={`${account.app}:${account.id}`} account={account} now={now} />)}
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
