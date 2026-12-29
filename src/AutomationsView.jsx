import { useEffect, useId, useMemo, useRef, useState } from 'react'
import { ArrowRight, CalendarDots, MagnifyingGlass, Plus, WarningCircle, X } from '@phosphor-icons/react'
import AutomationForm from './AutomationForm.jsx'
import AutomationReview, { useRunReview } from './AutomationReview.jsx'
import AutomationRule from './AutomationRule.jsx'
import AutomationStarter from './AutomationStarter.jsx'
import BotRoutines from './BotRoutines.jsx'
import LimitRules from './LimitRules.jsx'
import LoadingIndicator from './LoadingIndicator.jsx'
import { useConsole } from './state/console.jsx'
import { PageMachinePicker } from './PageMachine.jsx'
import { usePageMachine } from './page-machine.js'
import { RULE_EMPTY_NONE, machineNotice, ruleCountLine, ruleEmptyLine, searchRules } from './automation.js'
import { waitingRows } from './automation-review.js'
import { onJobRequest, takeJobRequest } from './chat-to-job.js'
import { useKeyboard } from './keyboard.jsx'
import { signedIn } from './cloud.js'
import { errorCopy } from './error-copy.js'
import { useLimitRules } from './use-limit-rules.js'
import { nextRunLabel, nextScheduledRule } from './next-run.js'
import { routinesRequest } from './routines.js'
import { RULE_GONE, registerRuleRun, ruleCannotRun, ruleControl, ruleRequest } from './rule-run.js'
import { PhoneAction } from './phone/PhoneHeader.jsx'
import './devices.css'
import './automations.css'

const VIEWS = [
  { id: 'rules', label: 'Rules' },
  { id: 'routines', label: 'Bot routines' },
  { id: 'activity', label: 'Run activity' },
]

export default function AutomationsView({ onOpenChat, searchTarget = null }) {
  const {
    api, automations, automationsAnswered, automationsError, capabilities, cloud,
    machines, machinesAnswered, projects, removeAutomation, enableAutomation, runAutomation,
    stopChat, chats, sessions,
  } = useConsole()
  const kb = useKeyboard()
  const elsewhere = usePageMachine()
  const [view, setView] = useState('rules')
  const [showAllRuns, setShowAllRuns] = useState(false)
  const [selected, setSelected] = useState(null)
  const [editing, setEditing] = useState(null)
  const [editingLimit, setEditingLimit] = useState(null)
  const limits = useLimitRules(api)
  const hasLimits = Boolean(limits.saved && (limits.saved.rules.length || Object.keys(limits.saved.switches).length))
  const [starting, setStarting] = useState(false)
  const [addingRoutine, setAddingRoutine] = useState(false)
  const [query, setQuery] = useState('')
  const [busyId, setBusyId] = useState(null)
  const [error, setError] = useState(null)
  const workspaceId = useId()
  const actionLock = useRef(false)
  const lastFailure = useRef(null)
  const tabRefs = useRef({})
  const ruleRefs = useRef(new Map())
  useEffect(() => {
    if (!searchTarget?.record) return
    setView('rules')
    setQuery('')
    setSelected(searchTarget.record)
    const frame = requestAnimationFrame(() => ruleRefs.current.get(searchTarget.record)?.focus())
    return () => cancelAnimationFrame(frame)
  }, [searchTarget])

  // The chat of a run asks for its rule, before this page opens or while it is.
  // A rule or a draft asked for is this computer's: the page of another machine
  // leaves it for the one that opens in its place.
  useEffect(() => {
    if (elsewhere) return undefined
    const show = (id) => {
      setView('rules')
      setQuery('')
      setSelected(id)
      requestAnimationFrame(() => ruleRefs.current.get(id)?.focus())
    }
    const asked = ruleRequest.take()
    if (asked) show(asked)
    return ruleRequest.follow(show)
  }, [elsewhere])

  // A bot's panel asks for the routines of every bot.
  useEffect(() => {
    const show = () => setView('routines')
    if (routinesRequest.take()) show()
    return routinesRequest.follow(show)
  }, [])

  // A chat can stage a draft before navigation or send one to this open view.
  useEffect(() => {
    if (elsewhere) return undefined
    const open = (draft) => {
      setStarting(false)
      setEditing(draft)
    }
    const waiting = takeJobRequest()
    if (waiting) open(waiting)
    return onJobRequest(open)
  }, [elsewhere])

  const rules = automations ?? []
  const harnesses = capabilities?.harnesses ?? null
  const sessionIds = useMemo(() => new Set((sessions ?? []).map(({ id }) => id)), [sessions])
  const shown = useMemo(() => searchRules(rules, query, harnesses), [rules, query, harnesses])
  const filtering = query.trim().length > 0
  const review = useRunReview(rules)
  const waiting = useMemo(() => waitingRows(rules, { chats, sessions }), [rules, chats, sessions])
  const toReview = waiting.length + review.pending.length
  const machineRow = machineNotice({
    answered: machinesAnswered,
    machines: (machines ?? []).map((m) => ({ name: m.machine?.name, status: m.machine?.status })),
    signedIn: signedIn(cloud),
  })
  const now = Date.now()
  const next = nextScheduledRule(rules, (rule) => ruleCannotRun(rule, machines, { answered: machinesAnswered }) === null
    && ruleControl(rule, { chats, sessions }) === 'run', now)
  const enabled = rules.filter((rule) => rule.enabled).length

  const run = async (action, id) => {
    if (actionLock.current) return null
    actionLock.current = true
    setBusyId(id)
    setError(null)
    lastFailure.current = null
    try {
      return await action()
    } catch (err) {
      const message = errorCopy(err)
      lastFailure.current = message
      setError({ id, message })
      return null
    } finally {
      actionLock.current = false
      setBusyId(null)
    }
  }

  const runNow = async (rule) => {
    const session = await run(() => runAutomation(rule.id), rule.id)
    // Another device's answer does not say which chat it is when the chat is private.
    if (session?.id) onOpenChat?.(session.id)
    return session ?? null
  }
  const stopRuleChat = (rule) => {
    const id = rule?.last_chat
    if (id) return run(() => stopChat(id), rule.id)
  }

  const paletteRun = useRef(null)
  paletteRun.current = async (id) => {
    const rule = rules.find((candidate) => candidate.id === id)
    if (!rule) return { ok: false, error: RULE_GONE }
    if (actionLock.current) return { ok: false, error: 'An automation action is already in progress.' }
    const session = await runNow(rule)
    return session ? { ok: true } : { ok: false, error: lastFailure.current ?? null }
  }
  // The palette lists this computer's rules.
  useEffect(() => (elsewhere ? undefined : registerRuleRun((id) => paletteRun.current(id))), [elsewhere])

  const revealNext = (id) => {
    setSelected(id)
    setQuery('')
    requestAnimationFrame(() => ruleRefs.current.get(id)?.focus())
  }
  const chooseTab = (event, index) => {
    const targets = { ArrowLeft: (index + VIEWS.length - 1) % VIEWS.length,
      ArrowRight: (index + 1) % VIEWS.length, Home: 0, End: VIEWS.length - 1 }
    const target = targets[event.key]
    if (!Number.isInteger(target)) return
    event.preventDefault()
    const { id } = VIEWS[target]
    setView(id)
    tabRefs.current[id]?.focus()
  }

  const loading = !automationsAnswered && !automationsError
  const errorInLedger = error && view === 'rules' && automationsAnswered && shown.some((rule) => rule.id === error.id)

  return (
    <div className="automations">
      <div className="am-workspace">
        <PhoneAction icon={Plus} label={view === 'routines' ? 'New routine' : 'New rule'} onClick={() => (view === 'routines' ? setAddingRoutine(true) : setStarting(true))} />
        <header className="am-head" data-page-head="">
          <div>
            <h1>Automations</h1>
            <p>{view === 'routines' ? 'What your bots do without being asked.' : 'Start chats on a schedule or from a webhook, and let them go on after a limit.'}</p>
          </div>
          <div className="am-head-side">
            <PageMachinePicker />
            <button type="button" className="am-button am-button--primary" onClick={() => (view === 'routines' ? setAddingRoutine(true) : setStarting(true))}>
              <Plus size={16} aria-hidden="true" /> {view === 'routines' ? 'New routine' : 'New rule'}
            </button>
          </div>
        </header>

        <div className="am-tabs" role="tablist" aria-label="Automations">
          {VIEWS.map(({ id, label }, index) => (
            <button key={id} type="button" role="tab" id={`${workspaceId}-tab-${id}`} aria-controls={`${workspaceId}-panel-${id}`}
              ref={(node) => { tabRefs.current[id] = node }} aria-selected={view === id}
              tabIndex={view === id ? 0 : -1} onClick={() => setView(id)} onKeyDown={(event) => chooseTab(event, index)}>
              {label}
              {id === 'activity' && toReview > 0 && (
                <span className="am-tab-count" aria-label={`${toReview} to review`}>{toReview}</span>
              )}
            </button>
          ))}
        </div>

        {error && !errorInLedger && <p className="am-alert" role="alert"><WarningCircle size={16} aria-hidden="true" />{error.message}</p>}
        {automationsError && (
          <p className="am-alert" role="status">
            <WarningCircle size={16} aria-hidden="true" />
            {automationsAnswered ? 'Could not refresh the rules. Showing the last available list.' : 'Could not load rules. RMA will retry.'}
          </p>
        )}

        <section className="am-panel" id={`${workspaceId}-panel-rules`} role="tabpanel" aria-labelledby={`${workspaceId}-tab-rules`} hidden={view !== 'rules'}>
          {loading ? <LoadingIndicator className="am-loading" label="Loading rules" skeleton /> : automationsAnswered && (
            <>
              {rules.length > 0 && (
                <div className="am-overview">
                  <div className="am-upcoming">
                    <CalendarDots size={23} className="am-upcoming-icon" aria-hidden="true" />
                    <div>
                      <span className="am-caption">Next scheduled run</span>
                      {next ? (
                        <button type="button" className="am-upcoming-name" onClick={() => revealNext(next.rule.id)}>
                          <span className="pv">{next.rule.name}</span><ArrowRight size={14} aria-hidden="true" />
                        </button>
                      ) : <strong>No scheduled run</strong>}
                      <span className="am-upcoming-time">
                        {next ? nextRunLabel(next.rule, now) : 'No enabled schedule is ready to run.'}
                      </span>
                    </div>
                  </div>
                  <dl className="am-totals">
                    <div><dt>Enabled</dt><dd>{enabled}</dd></div>
                    <div><dt>Paused</dt><dd>{rules.length - enabled}</dd></div>
                  </dl>
                </div>
              )}

              {machineRow && (
                <div className="am-machine" role="status">
                  <p className="am-machine-text">{machineRow.text}</p>
                  <button type="button" className="am-button" onClick={() => kb.run(machineRow.action === 'account' ? 'view-account' : 'view-machines')}>
                    {machineRow.action === 'account' ? 'Sign in' : 'Open Machines'}
                  </button>
                </div>
              )}

              {rules.length === 0 ? !hasLimits && (
                <div className="am-empty">
                  <CalendarDots size={30} aria-hidden="true" />
                  <h2>{RULE_EMPTY_NONE}</h2>
                  <p>Pick when a chat should start and what it should do.</p>
                </div>
              ) : (
                <>
                  <div className="am-toolbar">
                    <h2>All rules <span className="am-count" aria-live="polite">{filtering ? ruleCountLine(shown.length, rules.length) : rules.length}</span></h2>
                    <div className="am-search">
                      <MagnifyingGlass size={15} aria-hidden="true" />
                      <input className="am-search-input" aria-label="Search rules" placeholder="Search rules"
                        value={query} spellCheck={false} autoComplete="off"
                        onChange={(e) => setQuery(e.target.value)}
                        onKeyDown={(e) => {
                          if (e.key !== 'Escape') return
                          e.preventDefault()
                          if (query) setQuery('')
                          else e.currentTarget.blur()
                        }}
                      />
                      {query && <button type="button" className="am-icon am-search-clear" aria-label="Clear search"
                        onClick={(e) => { setQuery(''); e.currentTarget.previousElementSibling?.focus() }}>
                        <X size={14} aria-hidden="true" />
                      </button>}
                    </div>
                  </div>
                  <div className="am-list">
                    {shown.length > 0 ? (
                      <>
                        <div className="am-columns" aria-hidden="true"><span>Rule</span><span>Timing</span></div>
                        <ul className="am-ledger">
                          {shown.map((rule) => (
                            <AutomationRule key={rule.id}
                              {...{ rule, harnesses, projects, machines, machinesAnswered, now, busyId, chats, sessions, sessionIds, onOpenChat }}
                              daemonUrl={api?.url}
                              actionError={error?.id === rule.id ? error.message : null}
                              expanded={selected === rule.id}
                              disclosureRef={(node) => { if (node) ruleRefs.current.set(rule.id, node); else ruleRefs.current.delete(rule.id) }}
                              onToggle={() => setSelected((current) => current === rule.id ? null : rule.id)}
                              onEdit={() => setEditing(rule)}
                              onRun={() => runNow(rule)}
                              onStop={() => stopRuleChat(rule)}
                              onEnable={() => run(() => enableAutomation(rule.id, !rule.enabled), rule.id)}
                              onRemove={async () => {
                                const removed = await run(() => removeAutomation(rule.id), rule.id)
                                if (removed !== null) {
                                  setSelected(null)
                                  tabRefs.current.rules?.focus({ preventScroll: true })
                                }
                              }}
                            />
                          ))}
                        </ul>
                      </>
                    ) : <p className="am-search-empty pv" role="status">{ruleEmptyLine(query)}</p>}
                  </div>
                </>
              )}
              {hasLimits && <LimitRules limits={limits} harnesses={harnesses} projects={projects ?? []}
                sessionIds={sessionIds} onOpenChat={onOpenChat} onEdit={setEditingLimit} />}
            </>
          )}
        </section>

        <section className="am-panel" id={`${workspaceId}-panel-routines`} role="tabpanel" aria-labelledby={`${workspaceId}-tab-routines`} hidden={view !== 'routines'}>
          {view === 'routines' && <BotRoutines onOpenChat={onOpenChat} adding={addingRoutine} onAdding={setAddingRoutine} />}
        </section>

        <section className="am-panel" id={`${workspaceId}-panel-activity`} role="tabpanel" aria-labelledby={`${workspaceId}-tab-activity`} hidden={view !== 'activity'}>
          {view === 'activity' && (loading ? <LoadingIndicator className="am-loading" label="Loading run activity" skeleton />
            : automationsAnswered && <AutomationReview {...{ rules, review, waiting, chats, sessions, sessionIds, onOpenChat, showAll: showAllRuns, setShowAll: setShowAllRuns }} />)}
        </section>
      </div>

      {starting && (
        <AutomationStarter limits={limits.saved !== null} onClose={() => setStarting(false)} onDraft={(draft) => {
          setStarting(false)
          setEditing(draft)
        }} />
      )}
      {editing != null && <AutomationForm key={editing.id ?? 'new'} rule={editing} limits={limits} onClose={() => setEditing(null)} />}
      {editingLimit && <AutomationForm key={editingLimit.id} rule={null} limits={limits} limitRule={editingLimit} onClose={() => setEditingLimit(null)} />}
    </div>
  )
}
