import { useId, useState } from 'react'
import { ArrowUpRight, CaretRight, HourglassMedium, PencilSimple, TrashSimple, WarningCircle } from '@phosphor-icons/react'
import MotionFold from './MotionFold.jsx'
import { harnessLabel } from './harness-names.js'
import { errorCopy } from './error-copy.js'
import { projectName } from './projects.js'
import { limitRunWords, limitSteps } from './limit-rule.js'
import { armRow, rowIsArmed } from './row-confirm.js'
import { useArmedRow } from './use-armed-row.js'
import './limit-rules.css'

const AT = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' })

function LimitRule({ rule, appName, projects, sessionIds, onOpenChat, onEdit, onEnable, onRemove }) {
  const detailId = useId()
  const [open, setOpen] = useState(false)
  const [armed, setArmed] = useState(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState(null)
  const armWatch = useArmedRow(armed, setArmed)
  const project = projects.find((p) => p.folders.includes(rule.workspace))
  const last = rule.runs?.[0]
  const run = async (action) => {
    setBusy(true)
    setError(null)
    try {
      await action()
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setBusy(false)
    }
  }
  return (
    <li className="am-rule">
      <div className="am-rule-main lr-main">
        <button type="button" className="am-rule-disclosure" aria-controls={detailId} aria-expanded={open} onClick={() => setOpen(!open)}>
          <CaretRight size={13} className="am-rule-caret" aria-hidden="true" />
          <span className="lr-icon"><HourglassMedium size={18} aria-hidden="true" /></span>
          <span className="am-rule-body">
            <span className="am-name pv">{rule.name}</span>
            <span className="am-rule-meta">
              <span>{appName}</span>
              <span className={rule.workspace ? 'pv' : undefined}>{!rule.workspace ? 'All chats' : project ? projectName(project) : rule.workspace}</span>
            </span>
          </span>
        </button>
        <div className="am-timing">
          <span className="am-timing-main">{rule.enabled ? 'At a limit' : 'Paused'}</span>
          <span className="am-timing-last">{last ? AT.format(last.at) : 'Never ran'}</span>
        </div>
      </div>
      {error && <p className="am-rule-note am-action-error" role="alert"><WarningCircle size={14} aria-hidden="true" />{error}</p>}
      <MotionFold id={detailId} open={open}>
        {open && (
          <div className="lr-detail">
            <p className="lr-steps pv">{limitSteps(rule)}</p>
            {rule.runs?.length > 0 && (
              <ol className="lr-runs" aria-label="Run history">
                {rule.runs.map((each) => {
                  const { state, detail } = limitRunWords(each)
                  const there = sessionIds.has(each.chat)
                  const words = (
                    <>
                      <time dateTime={new Date(each.at).toISOString()}>{AT.format(each.at)}</time>
                      <span className="lr-run-state" data-state={each.state}>{state}</span>
                      {detail && <span>{detail}</span>}
                    </>
                  )
                  return (
                    <li key={`${each.at}-${each.chat}`}>
                      {there
                        ? <button type="button" className="lr-run" title="Open the chat" onClick={() => onOpenChat?.(each.chat)}>{words}<ArrowUpRight size={13} aria-hidden="true" /></button>
                        : <div className="lr-run">{words}</div>}
                    </li>
                  )
                })}
              </ol>
            )}
            <div className="lr-actions">
              <button type="button" className="am-button" disabled={busy} onClick={onEdit}><PencilSimple size={16} aria-hidden="true" /> Edit rule</button>
              <button type="button" className="am-button" disabled={busy} onClick={() => run(onEnable)}>{rule.enabled ? 'Pause rule' : 'Enable rule'}</button>
              {rowIsArmed(armed, rule.id) ? (
                <button type="button" className="am-button am-remove am-remove--armed" ref={armWatch.buttonRef} onBlur={armWatch.onBlur}
                  disabled={busy} title="There is no undo" onClick={() => run(onRemove)}>{busy ? 'Removing…' : 'Remove it'}</button>
              ) : (
                <button type="button" className="am-button am-remove" disabled={busy} onClick={() => setArmed((current) => armRow(current, rule.id))}>
                  <TrashSimple size={14} aria-hidden="true" /> Remove
                </button>
              )}
            </div>
          </div>
        )}
      </MotionFold>
    </li>
  )
}

function Switch({ from, to, onForget }) {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState(null)
  return (
    <li className="lr-switch">
      <p>When {from} hits a limit, chats go on in {to}.{error && <span role="alert"> {error}</span>}</p>
      <button type="button" className="am-button" disabled={busy} aria-label={`Turn off the switch from ${from} to ${to}`} onClick={async () => {
        setBusy(true)
        setError(null)
        try { await onForget() } catch (err) { setError(errorCopy(err)); setBusy(false) }
      }}>Turn off</button>
    </li>
  )
}

/// What happens by itself when an App hits a limit: the automations that send
/// a request, and the switches a person chose to always make.
export default function LimitRules({ limits, harnesses, projects, sessionIds, onOpenChat, onEdit }) {
  const { rules, switches } = limits.saved
  const pairs = Object.entries(switches)
  if (!rules.length && !pairs.length) return null
  const name = (id) => harnessLabel(id, harnesses)
  return (
    <section className="lr" aria-labelledby="lr-title">
      <h2 id="lr-title">When an App hits a limit</h2>
      {rules.length > 0 && (
        <ul className="am-ledger">
          {rules.map((rule) => (
            <LimitRule key={rule.id} rule={rule} appName={name(rule.harness)} {...{ projects, sessionIds, onOpenChat }}
              onEdit={() => onEdit(rule)} onEnable={() => limits.enable(rule.id, !rule.enabled)} onRemove={() => limits.remove(rule.id)} />
          ))}
        </ul>
      )}
      {pairs.length > 0 && (
        <ul className="lr-switches">
          {pairs.map(([from, to]) => <Switch key={from} from={name(from)} to={name(to)} onForget={() => limits.setSwitch(from, null)} />)}
        </ul>
      )}
    </section>
  )
}
