// Natural-Language Routine Box, unified 5-band Routines / Goals / Proactive
// Checks list, Proactive Findings feedback controls, and collapsible Personal
// Chief of Staff drawer.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import {
  ArrowCounterClockwise,
  BellRinging,
  CaretDown,
  CaretRight,
  Check,
  CheckCircle,
  Clock,
  Crown,
  Pause,
  Play,
  Sparkle,
  ThumbsDown,
  ThumbsUp,
  TrashSimple,
  WarningCircle,
  X,
} from '@phosphor-icons/react'
import PickerMenu from './PickerMenu.jsx'
import { createBotsClient } from './bots.js'
import { botsView } from './bot-chats.js'
import { newRequestId } from './api/daemon.js'
import { requestApp } from './app-requests.js'
import { errorCopy } from './error-copy.js'
import { useConsole } from './state/console.jsx'
import './BotSurfaces.css'

// ---- Pure helpers (tested directly in src/bot-surfaces.test.js) ----

export const ROUTINE_BANDS = [
  { id: 'running', label: 'Running', order: 1 },
  { id: 'warning', label: 'Warning', order: 2 },
  { id: 'scheduled_on', label: 'Scheduled', order: 3 },
  { id: 'event_or_manual', label: 'Event / Manual', order: 4 },
  { id: 'off_or_done', label: 'Paused / Done', order: 5 },
]

export const STARTER_ROUTINE_EXAMPLES = [
  'Every weekday at 9am review open pull requests and summarize blockers',
  'Every 4 hours let me know if any urgent issue needs attention',
  'Every Monday at 8am prepare a weekly release readiness brief',
]

export const CHECKIN_CADENCES = [
  { id: 'every_hour', label: 'Every hour' },
  { id: 'every_4_hours', label: 'Every 4 hours' },
  { id: 'twice_daily', label: 'Twice a day' },
  { id: 'once_daily', label: 'Once a day' },
]

export const SCHEDULE_PRESETS = [
  { id: '*/30 * * * *', label: 'Every 30 minutes' },
  { id: '0 * * * *', label: 'Every hour' },
  { id: '0 9 * * 1-5', label: 'Weekdays at 9:00 AM' },
  { id: '0 9 * * *', label: 'Every day at 9:00 AM' },
  { id: '0 9 * * 1', label: 'Every Monday at 9:00 AM' },
]

export const EVENT_SOURCES = [
  { id: 'github', label: 'GitHub' },
  { id: 'linear', label: 'Linear' },
  { id: 'slack', label: 'Slack' },
  { id: 'webhook', label: 'Webhook' },
]

export const COVERAGE_MODES = [
  { id: 'report_to_chief', label: 'Report to Chief' },
  { id: 'reach_directly', label: 'Reach directly' },
  { id: 'excluded', label: 'Excluded' },
]

const BAND_INDEX = new Map(ROUTINE_BANDS.map((b) => [b.id, b]))

export function resolveRoutineBand(row) {
  if (!row || typeof row !== 'object') return 'off_or_done'
  const raw = String(row.band ?? '').trim().toLowerCase()
  if (BAND_INDEX.has(raw)) return raw
  if (raw === 'scheduled') return 'scheduled_on'
  if (raw === 'event' || raw === 'manual') return 'event_or_manual'
  if (raw === 'paused' || raw === 'done' || raw === 'off') return 'off_or_done'
  if (row.running) return 'running'
  if (
    row.last_error ||
    row.last_run_status === 'failed' ||
    row.last_run_status === 'stopped_max_steps' ||
    row.last_run_status === 'stopped_loop'
  ) {
    return 'warning'
  }
  if (row.kind === 'goal') {
    return row.enabled !== false && row.status !== 'paused' && row.status !== 'completed'
      ? 'event_or_manual'
      : 'off_or_done'
  }
  return row.enabled !== false ? 'scheduled_on' : 'off_or_done'
}

/**
 * Groups unified routines, goals, and proactive checks into the exact 5
 * priority bands (Running, Warning, Scheduled, Event / Manual, Paused / Done),
 * sorting each band by next fire time and then name.
 */
export function groupRoutineBands(rows) {
  const buckets = new Map(ROUTINE_BANDS.map((band) => [band.id, []]))
  for (const row of Array.isArray(rows) ? rows : []) {
    if (!row || typeof row !== 'object') continue
    const bandId = resolveRoutineBand(row)
    buckets.get(bandId).push({ ...row, band: bandId })
  }
  return ROUTINE_BANDS.map((band) => {
    const items = buckets.get(band.id).sort((a, b) => {
      const aNext = typeof a.next_fire_at_ms === 'number' ? a.next_fire_at_ms : Number.POSITIVE_INFINITY
      const bNext = typeof b.next_fire_at_ms === 'number' ? b.next_fire_at_ms : Number.POSITIVE_INFINITY
      if (aNext !== bNext) return aNext - bNext
      return String(a.name ?? a.title ?? '').localeCompare(String(b.name ?? b.title ?? ''))
    })
    return {
      id: band.id,
      label: band.label,
      order: band.order,
      items,
    }
  })
}

/**
 * Builds a concise plain-English summary line for a unified routine/goal/check-in row.
 */
export function formatRoutineSentence(row) {
  if (!row || typeof row !== 'object') return ''
  const parts = []
  const starts = String(row.starts ?? row.cron_5 ?? '').trim()
  const does = String(row.does ?? (row.kind === 'check_in' ? 'Only tell you' : 'Act for you')).trim()
  const what = String(row.what ?? row.instruction ?? row.name ?? '').trim()
  const until = String(row.until ?? row.success_criteria ?? '').trim()
  if (starts) parts.push(starts)
  if (does) parts.push(does)
  if (what) parts.push(what)
  if (until) parts.push(`until ${until}`)
  return parts.join(' - ')
}

/**
 * Formats the zero-write `POST /routines/read` outcome into user-facing copy.
 */
export function routineReadStatusCopy(outcome) {
  if (!outcome || typeof outcome !== 'object') {
    return {
      status: 'not_routine',
      tone: 'muted',
      title: 'Could not read routine',
      detail: 'Describe when the Bot should run and what it should do.',
      missing: null,
      fix: null,
    }
  }
  switch (outcome.status) {
    case 'ready': {
      const draft = outcome.draft ?? {}
      const mode = draft.does === 'only_tell' ? 'Proactive check' : draft.starts === 'event' ? 'Event goal' : 'Routine'
      return {
        status: 'ready',
        tone: 'ok',
        title: `${mode} ready`,
        detail: draft.name || draft.what || 'Ready to create.',
        missing: null,
        fix: null,
      }
    }
    case 'needs_more': {
      const missing = String(outcome.missing ?? 'time').trim().toLowerCase()
      const missingCopy =
        missing === 'event'
          ? 'Name which App event should start this routine.'
          : missing === 'once'
            ? 'Pick a repeating schedule or run this once in a chat.'
            : 'Choose when or how often this routine should run.'
      return {
        status: 'needs_more',
        tone: 'accent',
        title: `Needs ${missing}`,
        detail: missingCopy,
        missing,
        fix: null,
      }
    }
    case 'refused':
      return {
        status: 'refused',
        tone: 'danger',
        title: 'Cannot schedule this routine',
        detail: String(outcome.detail ?? 'This request cannot be scheduled as a routine.').trim(),
        missing: null,
        fix: outcome.fix ?? null,
      }
    case 'not_routine':
    default:
      return {
        status: 'not_routine',
        tone: 'muted',
        title: 'Not a routine',
        detail: String(outcome.detail ?? "Couldn't read that as a routine.").trim(),
        missing: null,
        fix: null,
      }
  }
}

export function cadenceLabel(cadence) {
  const key = String(cadence ?? '').trim().toLowerCase()
  return CHECKIN_CADENCES.find((c) => c.id === key)?.label ?? String(cadence ?? 'Every 4 hours')
}

export function coverageModeLabel(mode) {
  const key = String(mode ?? '').trim().toLowerCase()
  return COVERAGE_MODES.find((c) => c.id === key)?.label ?? 'Report to Chief'
}

export function localTimezone() {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC'
  } catch {
    return 'UTC'
  }
}

// ---- React component ----

export default function RoutineBox({
  onOpenChat = null,
  onConnectApp = null,
} = {}) {
  const consoleState = useConsole()
  const api = consoleState?.api ?? null
  const botsClient = useMemo(() => createBotsClient({ api }), [api])

  const [bots, setBots] = useState([])
  const [selectedBotId, setSelectedBotId] = useState('')
  const [sentence, setSentence] = useState('')
  const [submitting, setSubmitting] = useState(false)
  const [picker, setPicker] = useState(null)

  const [rows, setRows] = useState([])
  const [findings, setFindings] = useState([])
  const [loading, setLoading] = useState(true)
  const [loadError, setLoadError] = useState(null)
  const [busyRowId, setBusyRowId] = useState(null)

  // Anchored composer feedback / needs_more inline finish form / undo toast.
  const [readOutcome, setReadOutcome] = useState(null)
  const [finishCron, setFinishCron] = useState('0 9 * * 1-5')
  const [finishCadence, setFinishCadence] = useState('every_4_hours')
  const [finishEventSource, setFinishEventSource] = useState('github')
  const [finishEventName, setFinishEventName] = useState('pull_request.opened')
  const [toast, setToast] = useState(null)
  const toastTimerRef = useRef(null)

  // Chief of Staff collapsible drawer state.
  const [chiefOpen, setChiefOpen] = useState(false)
  const [chief, setChief] = useState(null)
  const [chiefCadence, setChiefCadence] = useState('every_4_hours')
  const [chiefCoverage, setChiefCoverage] = useState({})
  const [chiefInstructions, setChiefInstructions] = useState('')
  const [chiefBusy, setChiefBusy] = useState(false)
  const [chiefFilter, setChiefFilter] = useState('all')
  const [chiefMessage, setChiefMessage] = useState(null)

  const showToast = useCallback((nextToast) => {
    if (toastTimerRef.current) clearTimeout(toastTimerRef.current)
    setToast(nextToast)
    if (nextToast) {
      toastTimerRef.current = setTimeout(() => setToast(null), 9000)
    }
  }, [])

  useEffect(
    () => () => {
      if (toastTimerRef.current) clearTimeout(toastTimerRef.current)
    },
    [],
  )

  const loadAll = useCallback(async () => {
    setLoading(true)
    setLoadError(null)
    try {
      const botsRes = await botsClient.list()
      const botList = botsRes?.workspace?.bots ?? []
      setBots(botList)
      setSelectedBotId((current) => {
        if (current && botList.some((b) => b.config.id === current)) return current
        return botList[0]?.config?.id ?? ''
      })

      if (!api?.ready || typeof api.call !== 'function') {
        setRows([])
        setFindings([])
        setChief(null)
        return
      }

      const [rtRes, itemsRes, chiefRes] = await Promise.allSettled([
        api.call('GET', '/routines'),
        api.call('GET', '/check-in-items'),
        api.call('GET', '/chief-of-staff'),
      ])

      if (rtRes.status === 'fulfilled') {
        const merged = Array.isArray(rtRes.value?.rows)
          ? rtRes.value.rows
          : Array.isArray(rtRes.value?.routines)
            ? rtRes.value.routines.map((r) => ({
                id: r.id,
                kind: 'routine',
                bot_id: r.bot_id,
                name: r.name,
                what: r.instruction,
                starts: `${r.cron_5} (${r.timezone ?? 'UTC'})`,
                does: 'Act for you',
                until: null,
                band: resolveRoutineBand(r),
                enabled: r.enabled !== false,
                next_fire_at_ms: r.next_fire_at_ms ?? null,
                last_error: r.last_error ?? null,
              }))
            : []
        setRows(merged)
      }
      if (itemsRes.status === 'fulfilled') {
        const list = Array.isArray(itemsRes.value?.items) ? itemsRes.value.items : []
        setFindings(list.filter((item) => item && item.status !== 'dismissed'))
      }
      if (chiefRes.status === 'fulfilled') {
        const cfg = chiefRes.value?.chief_of_staff ?? chiefRes.value?.config ?? null
        setChief(cfg)
        if (cfg) {
          setChiefCadence(cfg.cadence ?? 'every_4_hours')
          setChiefCoverage(cfg.coverage && typeof cfg.coverage === 'object' ? cfg.coverage : {})
          setChiefInstructions(String(cfg.instructions ?? ''))
        }
      }
    } catch (err) {
      setLoadError(errorCopy(err))
    } finally {
      setLoading(false)
    }
  }, [api, botsClient])

  useEffect(() => {
    void loadAll()
  }, [loadAll])

  const botsById = useMemo(() => new Map(bots.map((b) => [b.config.id, b])), [bots])
  const selectedBot = selectedBotId ? botsById.get(selectedBotId) ?? null : null
  const bands = useMemo(() => groupRoutineBands(rows), [rows])
  const totalRows = rows.length

  const resolveBotIdForDraft = (draft) => {
    const raw = String(draft?.bot_id ?? selectedBotId ?? '').trim()
    if (raw) {
      if (botsById.has(raw)) return raw
      const byHandle = bots.find((b) => b.config.handle?.toLowerCase() === raw.toLowerCase())
      if (byHandle) return byHandle.config.id
    }
    return bots[0]?.config?.id ?? ''
  }

  const commitDraft = async (draft, overrides = {}) => {
    if (!api?.ready) {
      setLoadError('Connect to the local daemon to create Bot routines.')
      return
    }
    const botId = resolveBotIdForDraft(draft)
    if (!botId) {
      setLoadError('Create or pick a Bot first.')
      return
    }
    const tz = draft?.timezone || localTimezone()
    const does = overrides.does ?? draft?.does ?? 'act'
    const starts = overrides.starts ?? draft?.starts ?? 'schedule'

    if (does === 'only_tell') {
      const cadence = overrides.cadence ?? draft?.how_often ?? 'every_4_hours'
      const res = await api.call('POST', '/check-ins', {
        bot_id: botId,
        subject: draft?.name || sentence.trim().slice(0, 56) || 'Proactive check',
        instruction: draft?.what || sentence.trim(),
        cadence,
      })
      const ci = res?.check_in ?? null
      setSentence('')
      setReadOutcome(null)
      showToast({
        kind: 'check_in',
        id: ci?.id ?? null,
        text: `Proactive check created (${cadenceLabel(cadence)}).`,
      })
      await loadAll()
      return
    }

    if (starts === 'event' && !overrides.cron_5 && !draft?.cron_5) {
      const goalRes = await api.call('POST', '/goals', {
        bot_id: botId,
        title: draft?.name || sentence.trim().slice(0, 56) || 'Event goal',
        instruction: draft?.what || sentence.trim(),
        success_criteria: draft?.done_when ?? null,
        ends_when_met: Boolean(draft?.done_when),
        recurring: !draft?.done_when,
      })
      const goalId = goalRes?.goal?.id
      if (goalId && overrides.eventSource && overrides.eventName) {
        await api.call('POST', `/goals/${encodeURIComponent(goalId)}/triggers`, {
          source: overrides.eventSource,
          event: overrides.eventName,
        })
      }
      setSentence('')
      setReadOutcome(null)
      showToast({
        kind: 'goal',
        id: goalId ?? null,
        text: `Goal created for @${botsById.get(botId)?.config?.handle ?? botId}.`,
      })
      await loadAll()
      return
    }

    const cron5 = overrides.cron_5 ?? draft?.cron_5 ?? '0 9 * * 1-5'
    const res = await api.call('POST', '/routines', {
      bot_id: botId,
      name: draft?.name || sentence.trim().slice(0, 56) || 'Scheduled routine',
      instruction: draft?.what || sentence.trim(),
      cron_5: cron5,
      timezone: tz,
      enabled: true,
    })
    const created = res?.routine ?? null
    setSentence('')
    setReadOutcome(null)
    showToast({
      kind: 'routine',
      id: created?.id ?? null,
      text: `Routine "${created?.name ?? draft?.name ?? 'Scheduled routine'}" created.`,
      canUndo: Boolean(created?.id),
    })
    await loadAll()
  }

  const handleSubmitSentence = async (e) => {
    e?.preventDefault()
    const clean = sentence.trim()
    if (!clean || submitting) return
    if (!api?.ready) {
      setLoadError('Connect to the local daemon to read and schedule routines.')
      return
    }
    setSubmitting(true)
    setLoadError(null)
    setReadOutcome(null)
    try {
      const outcome = await api.call('POST', '/routines/read', {
        bot_id: selectedBotId || null,
        sentence: clean,
        timezone: localTimezone(),
        request_id: newRequestId(),
      })
      if (outcome?.status === 'ready') {
        await commitDraft(outcome.draft)
      } else {
        setReadOutcome(outcome)
      }
    } catch (err) {
      setLoadError(errorCopy(err))
    } finally {
      setSubmitting(false)
    }
  }

  const handleFinishNeedsMore = async (e) => {
    e?.preventDefault()
    if (!readOutcome?.draft || submitting) return
    setSubmitting(true)
    setLoadError(null)
    try {
      const draft = readOutcome.draft
      if (readOutcome.missing === 'event') {
        await commitDraft(draft, {
          starts: 'event',
          eventSource: finishEventSource,
          eventName: finishEventName.trim() || 'event',
        })
      } else if (draft.does === 'only_tell') {
        await commitDraft(draft, {
          does: 'only_tell',
          cadence: finishCadence,
        })
      } else {
        await commitDraft(draft, {
          starts: 'schedule',
          cron_5: finishCron.trim() || '0 9 * * 1-5',
        })
      }
    } catch (err) {
      setLoadError(errorCopy(err))
    } finally {
      setSubmitting(false)
    }
  }

  const handleUndoToast = async () => {
    if (!toast?.id || !api?.ready) return
    setBusyRowId(toast.id)
    try {
      await api.call('DELETE', `/routines/${encodeURIComponent(toast.id)}`)
      showToast({ kind: 'info', id: null, text: 'Routine removed.' })
      await loadAll()
    } catch (err) {
      setLoadError(errorCopy(err))
    } finally {
      setBusyRowId(null)
    }
  }

  const runRowAction = async (rowId, fn) => {
    if (busyRowId || !api?.ready) return
    setBusyRowId(rowId)
    setLoadError(null)
    try {
      await fn()
      await loadAll()
    } catch (err) {
      setLoadError(errorCopy(err))
    } finally {
      setBusyRowId(null)
    }
  }

  const handleFindingFeedback = async (itemId, feedback) => {
    await runRowAction(itemId, async () => {
      await api.call('POST', `/check-in-items/${encodeURIComponent(itemId)}/feedback`, { feedback })
      showToast({
        kind: 'info',
        id: null,
        text: feedback === 'useful' ? 'Marked useful - Bot will keep raising similar items.' : 'Marked not useful - Bot will hold back similar items.',
      })
    })
  }

  const handleDismissFinding = async (itemId) => {
    await runRowAction(itemId, async () => {
      await api.call('POST', `/check-in-items/${encodeURIComponent(itemId)}/dismiss`)
    })
  }

  const handleSaveChiefSetup = async () => {
    if (!api?.ready || chiefBusy) return
    setChiefBusy(true)
    setChiefMessage(null)
    try {
      const res = await api.call('POST', '/chief-of-staff/set-up', {
        cadence: chiefCadence,
        coverage: chiefCoverage,
      })
      if (res?.chief_of_staff) setChief(res.chief_of_staff)
      setChiefMessage('Chief of Staff schedule and coverage saved.')
    } catch (err) {
      setChiefMessage(errorCopy(err))
    } finally {
      setChiefBusy(false)
    }
  }

  const handleSaveChiefInstructions = async () => {
    if (!api?.ready || chiefBusy || !chiefInstructions.trim()) return
    setChiefBusy(true)
    setChiefMessage(null)
    try {
      const res = await api.call('PUT', '/chief-of-staff/instructions', {
        instructions: chiefInstructions.trim(),
      })
      if (res?.chief_of_staff) {
        setChief(res.chief_of_staff)
        setChiefInstructions(res.chief_of_staff.instructions ?? chiefInstructions)
      }
      setChiefMessage('Chief of Staff instructions updated.')
    } catch (err) {
      setChiefMessage(errorCopy(err))
    } finally {
      setChiefBusy(false)
    }
  }

  const handleResetChiefInstructions = async () => {
    if (!api?.ready || chiefBusy) return
    setChiefBusy(true)
    setChiefMessage(null)
    try {
      const res = await api.call('POST', '/chief-of-staff/instructions/reset')
      if (res?.chief_of_staff) {
        setChief(res.chief_of_staff)
        setChiefInstructions(res.chief_of_staff.instructions ?? '')
      }
      setChiefMessage('Instructions reset to default.')
    } catch (err) {
      setChiefMessage(errorCopy(err))
    } finally {
      setChiefBusy(false)
    }
  }

  const handleRunChiefSweep = async () => {
    if (!api?.ready || chiefBusy) return
    setChiefBusy(true)
    setChiefMessage(null)
    try {
      const res = await api.call('POST', '/chief-of-staff/sweep')
      if (res?.chief_of_staff) setChief(res.chief_of_staff)
      const count = Array.isArray(res?.swept_bot_ids) ? res.swept_bot_ids.length : 0
      setChiefMessage(`Swept ${count} covered ${count === 1 ? 'Bot' : 'Bots'}.`)
      await loadAll()
    } catch (err) {
      setChiefMessage(errorCopy(err))
    } finally {
      setChiefBusy(false)
    }
  }

  const outcomeCopy = readOutcome ? routineReadStatusCopy(readOutcome) : null
  const closedItems = useMemo(() => {
    const raw = Array.isArray(chief?.closed_items) ? chief.closed_items : []
    const filtered = chiefFilter === 'all' ? raw : raw.filter((item) => item.disposition === chiefFilter)
    return filtered.slice().sort((a, b) => (b.recorded_at_ms ?? 0) - (a.recorded_at_ms ?? 0))
  }, [chief?.closed_items, chiefFilter])

  const openConnectApp = () => {
    if (onConnectApp) onConnectApp()
    else requestApp('view', { id: 'bots' })
  }

  return (
    <div className="bs-routine-box">
      <section className="bs-card bs-composer-card" aria-label="Natural-language routine composer">
        <div className="bs-card-head">
          <div>
            <h2>Tell a Bot what to run</h2>
            <p className="bs-muted">
              Write a plain-English schedule, proactive check, or outcome goal.
            </p>
          </div>
          <div className="bs-picker-wrap">
            <button
              type="button"
              className="bs-btn bs-btn--sm"
              data-picker="routine-bot"
              aria-haspopup="listbox"
              aria-expanded={picker?.kind === 'bot'}
              onClick={(e) =>
                setPicker(picker?.kind === 'bot' ? null : { kind: 'bot', opener: e.currentTarget })
              }
            >
              <span>{selectedBot ? `@${selectedBot.config.handle}` : 'Pick @Bot'}</span>
              <CaretDown size={12} aria-hidden="true" />
            </button>
            {picker?.kind === 'bot' && (
              <PickerMenu
                label="Bot"
                portal
                hideSearch={bots.length < 6}
                items={bots.map((b) => ({
                  id: b.config.id,
                  name: `@${b.config.handle}`,
                  detail: b.config.name,
                }))}
                groups={null}
                selectedId={selectedBotId}
                opener={picker.opener}
                onChoose={(id) => {
                  setSelectedBotId(id)
                  setPicker(null)
                }}
                onClose={() => setPicker(null)}
              />
            )}
          </div>
        </div>

        <form className="bs-nl-form" onSubmit={handleSubmitSentence}>
          <input
            type="text"
            className="bs-input bs-nl-input"
            value={sentence}
            onChange={(e) => {
              setSentence(e.target.value)
              if (readOutcome) setReadOutcome(null)
            }}
            placeholder="Every weekday at 9am check open PRs and post blockers..."
            aria-label="Describe a Bot routine in plain English"
            spellCheck={false}
          />
          <button
            type="submit"
            className="bs-btn bs-btn--primary"
            disabled={!sentence.trim() || submitting}
          >
            <Sparkle size={14} aria-hidden="true" />
            {submitting ? 'Reading...' : 'Add routine'}
          </button>
        </form>

        {!sentence.trim() && (
          <div className="bs-starters" role="group" aria-label="Starter routine examples">
            {STARTER_ROUTINE_EXAMPLES.map((example) => (
              <button
                key={example}
                type="button"
                className="bs-chip"
                onClick={() => setSentence(example)}
              >
                {example}
              </button>
            ))}
          </div>
        )}

        {/* Reserved non-shifting feedback slot below composer */}
        <div className="bs-status-slot" aria-live="polite">
          {toast && (
            <div className="bs-toast" role="status">
              <span className="bs-toast-text">
                <Check size={14} aria-hidden="true" />
                {toast.text}
              </span>
              <div className="bs-toast-actions">
                {toast.canUndo && toast.id && (
                  <button
                    type="button"
                    className="bs-btn bs-btn--sm"
                    disabled={busyRowId === toast.id}
                    onClick={handleUndoToast}
                  >
                    <ArrowCounterClockwise size={12} aria-hidden="true" />
                    Undo
                  </button>
                )}
                <button
                  type="button"
                  className="bs-icon-btn"
                  aria-label="Dismiss notice"
                  onClick={() => setToast(null)}
                >
                  <X size={12} aria-hidden="true" />
                </button>
              </div>
            </div>
          )}

          {outcomeCopy && readOutcome?.status === 'needs_more' && (
            <form className="bs-finish-box" onSubmit={handleFinishNeedsMore}>
              <div className="bs-finish-head">
                <strong>{outcomeCopy.title}</strong>
                <span>{outcomeCopy.detail}</span>
              </div>
              <div className="bs-finish-controls">
                {readOutcome.missing === 'event' ? (
                  <>
                    <button
                      type="button"
                      className="bs-btn bs-btn--sm"
                      data-picker="finish-event-source"
                      aria-haspopup="listbox"
                      aria-expanded={picker?.kind === 'event-source'}
                      onClick={(e) =>
                        setPicker(
                          picker?.kind === 'event-source'
                            ? null
                            : { kind: 'event-source', opener: e.currentTarget },
                        )
                      }
                    >
                      {EVENT_SOURCES.find((s) => s.id === finishEventSource)?.label ?? finishEventSource}
                      <CaretDown size={12} aria-hidden="true" />
                    </button>
                    {picker?.kind === 'event-source' && (
                      <PickerMenu
                        label="Event source"
                        portal
                        hideSearch
                        items={EVENT_SOURCES.map((s) => ({ id: s.id, name: s.label }))}
                        groups={null}
                        selectedId={finishEventSource}
                        opener={picker.opener}
                        onChoose={(id) => {
                          setFinishEventSource(id)
                          setPicker(null)
                        }}
                        onClose={() => setPicker(null)}
                      />
                    )}
                    <input
                      type="text"
                      className="bs-input bs-input--sm"
                      value={finishEventName}
                      onChange={(e) => setFinishEventName(e.target.value)}
                      placeholder="pull_request.opened"
                      aria-label="Event name"
                    />
                  </>
                ) : readOutcome.draft?.does === 'only_tell' ? (
                  <>
                    <button
                      type="button"
                      className="bs-btn bs-btn--sm"
                      data-picker="finish-cadence"
                      aria-haspopup="listbox"
                      aria-expanded={picker?.kind === 'finish-cadence'}
                      onClick={(e) =>
                        setPicker(
                          picker?.kind === 'finish-cadence'
                            ? null
                            : { kind: 'finish-cadence', opener: e.currentTarget },
                        )
                      }
                    >
                      {cadenceLabel(finishCadence)}
                      <CaretDown size={12} aria-hidden="true" />
                    </button>
                    {picker?.kind === 'finish-cadence' && (
                      <PickerMenu
                        label="Check cadence"
                        portal
                        hideSearch
                        items={CHECKIN_CADENCES.map((c) => ({ id: c.id, name: c.label }))}
                        groups={null}
                        selectedId={finishCadence}
                        opener={picker.opener}
                        onChoose={(id) => {
                          setFinishCadence(id)
                          setPicker(null)
                        }}
                        onClose={() => setPicker(null)}
                      />
                    )}
                  </>
                ) : (
                  <>
                    <button
                      type="button"
                      className="bs-btn bs-btn--sm"
                      data-picker="finish-schedule"
                      aria-haspopup="listbox"
                      aria-expanded={picker?.kind === 'finish-schedule'}
                      onClick={(e) =>
                        setPicker(
                          picker?.kind === 'finish-schedule'
                            ? null
                            : { kind: 'finish-schedule', opener: e.currentTarget },
                        )
                      }
                    >
                      {SCHEDULE_PRESETS.find((p) => p.id === finishCron)?.label ?? 'Custom schedule'}
                      <CaretDown size={12} aria-hidden="true" />
                    </button>
                    {picker?.kind === 'finish-schedule' && (
                      <PickerMenu
                        label="Schedule preset"
                        portal
                        hideSearch
                        items={SCHEDULE_PRESETS.map((p) => ({ id: p.id, name: p.label, detail: p.id }))}
                        groups={null}
                        selectedId={finishCron}
                        opener={picker.opener}
                        onChoose={(id) => {
                          setFinishCron(id)
                          setPicker(null)
                        }}
                        onClose={() => setPicker(null)}
                      />
                    )}
                    <input
                      type="text"
                      className="bs-input bs-input--sm bs-mono"
                      value={finishCron}
                      onChange={(e) => setFinishCron(e.target.value)}
                      aria-label="5-field cron schedule"
                      placeholder="0 9 * * 1-5"
                    />
                  </>
                )}
                <button type="submit" className="bs-btn bs-btn--primary bs-btn--sm" disabled={submitting}>
                  Finish
                </button>
                <button
                  type="button"
                  className="bs-btn bs-btn--sm"
                  onClick={() => setReadOutcome(null)}
                >
                  Cancel
                </button>
              </div>
            </form>
          )}

          {outcomeCopy && (readOutcome?.status === 'refused' || readOutcome?.status === 'not_routine') && (
            <div className={`bs-inline-banner bs-inline-banner--${outcomeCopy.tone}`} role="alert">
              <WarningCircle size={15} aria-hidden="true" />
              <div className="bs-inline-banner-copy">
                <strong>{outcomeCopy.title}</strong>
                <span>{outcomeCopy.detail}</span>
              </div>
              {outcomeCopy.fix === 'connect_app' && (
                <button type="button" className="bs-btn bs-btn--sm" onClick={openConnectApp}>
                  Connect App
                </button>
              )}
              <button
                type="button"
                className="bs-icon-btn"
                aria-label="Dismiss guidance"
                onClick={() => setReadOutcome(null)}
              >
                <X size={12} aria-hidden="true" />
              </button>
            </div>
          )}

          {loadError && (
            <p className="bs-inline-error" role="alert">
              {loadError}
            </p>
          )}
        </div>
      </section>

      {/* Open Proactive Findings with Useful / Not useful / Dismiss feedback */}
      {findings.length > 0 && (
        <section className="bs-section" aria-label="Proactive findings">
          <div className="bs-section-head">
            <h3>
              <BellRinging size={14} aria-hidden="true" />
              Proactive findings
            </h3>
            <span className="bs-count bs-count--accent">{findings.length}</span>
          </div>
          <div className="bs-list">
            {findings.map((item) => {
              const bot = botsById.get(item.bot_id)
              return (
                <article key={item.id} className="bs-row">
                  <div className="bs-row-main">
                    <div className="bs-row-title-line">
                      <span className="bs-row-title pv">{item.title}</span>
                      <span className="bs-mono bs-muted">
                        @{bot?.config?.handle ?? item.bot_id}
                      </span>
                      {item.feedback && (
                        <span className="bs-badge bs-badge--muted">
                          {item.feedback === 'useful' ? 'Marked useful' : 'Marked not useful'}
                        </span>
                      )}
                    </div>
                    {item.summary && <p className="bs-row-sub pv">{item.summary}</p>}
                  </div>
                  <div className="bs-row-actions">
                    <button
                      type="button"
                      className={`bs-btn bs-btn--sm${item.feedback === 'useful' ? ' is-on' : ''}`}
                      disabled={busyRowId === item.id}
                      onClick={() => handleFindingFeedback(item.id, 'useful')}
                    >
                      <ThumbsUp size={12} aria-hidden="true" />
                      Useful
                    </button>
                    <button
                      type="button"
                      className={`bs-btn bs-btn--sm${item.feedback === 'not_useful' ? ' is-on' : ''}`}
                      disabled={busyRowId === item.id}
                      onClick={() => handleFindingFeedback(item.id, 'not_useful')}
                    >
                      <ThumbsDown size={12} aria-hidden="true" />
                      Not useful
                    </button>
                    <button
                      type="button"
                      className="bs-btn bs-btn--sm"
                      disabled={busyRowId === item.id}
                      onClick={() => handleDismissFinding(item.id)}
                    >
                      Dismiss
                    </button>
                  </div>
                </article>
              )
            })}
          </div>
        </section>
      )}

      {/* 5-Band Unified Routines / Goals / Proactive Checks List */}
      <section className="bs-section" aria-label="Bot routines and goals">
        <div className="bs-section-head">
          <h3>Routines, goals, and proactive checks</h3>
          <span className="bs-count">{totalRows}</span>
        </div>

        {loading ? (
          <p className="bs-empty-line">Loading Bot routines...</p>
        ) : totalRows === 0 ? (
          <div className="bs-empty-box">
            <Clock size={18} aria-hidden="true" />
            <p>
              No Bot routines yet. Type what a Bot should do above, or click one of the starter sentences.
            </p>
          </div>
        ) : (
          <div className="bs-bands">
            {bands.map(
              (band) =>
                band.items.length > 0 && (
                  <div key={band.id} className={`bs-band bs-band--${band.id}`}>
                    <div className="bs-band-head">
                      <span className="bs-band-title">{band.label}</span>
                      <span className="bs-count">{band.items.length}</span>
                    </div>
                    <div className="bs-list">
                      {band.items.map((row) => {
                        const bot = botsById.get(row.bot_id)
                        const isBusy = busyRowId === row.id
                        return (
                          <article key={row.id} className="bs-row">
                            <div className="bs-row-main">
                              <div className="bs-row-title-line">
                                <span className="bs-row-title pv">{row.name}</span>
                                <span className="bs-badge bs-badge--muted">
                                  {row.kind === 'goal'
                                    ? 'Goal'
                                    : row.kind === 'check_in'
                                      ? 'Proactive check'
                                      : 'Routine'}
                                </span>
                                <span className="bs-mono bs-muted">
                                  @{bot?.config?.handle ?? row.bot_id}
                                </span>
                              </div>
                              <p className="bs-row-sub pv">{formatRoutineSentence(row)}</p>
                              {row.last_error && (
                                <p className="bs-row-error pv" role="status">
                                  {row.last_error}
                                </p>
                              )}
                            </div>

                            <div className="bs-row-actions">
                              {row.kind === 'routine' && (
                                <>
                                  <button
                                    type="button"
                                    className="bs-btn bs-btn--sm"
                                    disabled={isBusy}
                                    onClick={() =>
                                      runRowAction(row.id, async () => {
                                        const res = await api.call(
                                          'POST',
                                          `/routines/${encodeURIComponent(row.id)}/run`,
                                        )
                                        if (res?.error) throw new Error(res.error)
                                        // Named by its bot: no list carries a run that just started.
                                        if (res?.session_id) onOpenChat?.(row.bot_id ? botsView(row.bot_id, res.session_id) : res.session_id)
                                      })
                                    }
                                  >
                                    <Play size={12} aria-hidden="true" />
                                    Run
                                  </button>
                                  <button
                                    type="button"
                                    className="bs-btn bs-btn--sm"
                                    disabled={isBusy}
                                    onClick={() =>
                                      runRowAction(row.id, () =>
                                        api.call(
                                          'POST',
                                          `/routines/${encodeURIComponent(row.id)}/${row.enabled ? 'pause' : 'resume'}`,
                                        ),
                                      )
                                    }
                                  >
                                    {row.enabled ? (
                                      <>
                                        <Pause size={12} aria-hidden="true" />
                                        Pause
                                      </>
                                    ) : (
                                      <>
                                        <Play size={12} aria-hidden="true" />
                                        Resume
                                      </>
                                    )}
                                  </button>
                                  <button
                                    type="button"
                                    className="bs-icon-btn bs-icon-btn--danger"
                                    disabled={isBusy}
                                    aria-label={`Delete routine ${row.name}`}
                                    title="Delete routine"
                                    onClick={() =>
                                      runRowAction(row.id, () =>
                                        api.call('DELETE', `/routines/${encodeURIComponent(row.id)}`),
                                      )
                                    }
                                  >
                                    <TrashSimple size={14} aria-hidden="true" />
                                  </button>
                                </>
                              )}

                              {row.kind === 'goal' && (
                                <>
                                  {row.band !== 'off_or_done' && (
                                    <button
                                      type="button"
                                      className="bs-btn bs-btn--sm bs-btn--primary"
                                      disabled={isBusy}
                                      onClick={() =>
                                        runRowAction(row.id, () =>
                                          api.call('POST', `/goals/${encodeURIComponent(row.id)}/complete`),
                                        )
                                      }
                                    >
                                      <CheckCircle size={12} aria-hidden="true" />
                                      Complete
                                    </button>
                                  )}
                                  <button
                                    type="button"
                                    className="bs-btn bs-btn--sm"
                                    disabled={isBusy}
                                    onClick={() =>
                                      runRowAction(row.id, () =>
                                        api.call(
                                          'POST',
                                          `/goals/${encodeURIComponent(row.id)}/${row.enabled ? 'pause' : 'resume'}`,
                                        ),
                                      )
                                    }
                                  >
                                    {row.enabled ? 'Pause' : 'Resume'}
                                  </button>
                                </>
                              )}
                            </div>
                          </article>
                        )
                      })}
                    </div>
                  </div>
                ),
            )}
          </div>
        )}
      </section>

      {/* Collapsible Personal Chief of Staff Drawer */}
      <section className="bs-card bs-chief-drawer" aria-label="Chief of Staff">
        <button
          type="button"
          className="bs-collapse-trigger"
          aria-expanded={chiefOpen}
          onClick={() => setChiefOpen((open) => !open)}
        >
          <span className="bs-collapse-title">
            {chiefOpen ? <CaretDown size={14} aria-hidden="true" /> : <CaretRight size={14} aria-hidden="true" />}
            <Crown size={15} aria-hidden="true" />
            <span>Chief of Staff</span>
            <span className={`bs-badge ${chief?.enabled ? 'bs-badge--ok' : 'bs-badge--muted'}`}>
              {chief?.enabled ? `Active - ${cadenceLabel(chief.cadence)}` : 'Off'}
            </span>
          </span>
          <span className="bs-muted bs-caption">
            Sweeps covered Bots in read-only mode and triages what reaches you
          </span>
        </button>

        {chiefOpen && (
          <div className="bs-chief-body">
            <div className="bs-chief-row">
              <div className="bs-field-inline">
                <span className="bs-label">Sweep cadence</span>
                <button
                  type="button"
                  className="bs-btn bs-btn--sm"
                  data-picker="chief-cadence"
                  aria-haspopup="listbox"
                  aria-expanded={picker?.kind === 'chief-cadence'}
                  onClick={(e) =>
                    setPicker(
                      picker?.kind === 'chief-cadence'
                        ? null
                        : { kind: 'chief-cadence', opener: e.currentTarget },
                    )
                  }
                >
                  {cadenceLabel(chiefCadence)}
                  <CaretDown size={12} aria-hidden="true" />
                </button>
                {picker?.kind === 'chief-cadence' && (
                  <PickerMenu
                    label="Chief of Staff cadence"
                    portal
                    hideSearch
                    items={CHECKIN_CADENCES.map((c) => ({ id: c.id, name: c.label }))}
                    groups={null}
                    selectedId={chiefCadence}
                    opener={picker.opener}
                    onChoose={(id) => {
                      setChiefCadence(id)
                      setPicker(null)
                    }}
                    onClose={() => setPicker(null)}
                  />
                )}
              </div>

              <div className="bs-row-actions">
                <button
                  type="button"
                  className="bs-btn bs-btn--sm bs-btn--primary"
                  disabled={chiefBusy || !api?.ready}
                  onClick={handleSaveChiefSetup}
                >
                  Save setup
                </button>
                <button
                  type="button"
                  className="bs-btn bs-btn--sm"
                  disabled={chiefBusy || !api?.ready || !chief?.enabled}
                  onClick={handleRunChiefSweep}
                >
                  Run sweep now
                </button>
              </div>
            </div>

            {bots.length > 0 && (
              <div className="bs-chief-coverage">
                <span className="bs-label">Bot coverage</span>
                <div className="bs-list">
                  {bots.map((bundle) => {
                    const bid = bundle.config.id
                    const mode = chiefCoverage[bid] ?? 'report_to_chief'
                    const pickerKey = `chief-cov-${bid}`
                    return (
                      <div key={bid} className="bs-row bs-row--compact">
                        <span className="bs-row-title pv">
                          {bundle.config.name}{' '}
                          <span className="bs-mono bs-muted">@{bundle.config.handle}</span>
                        </span>
                        <button
                          type="button"
                          className="bs-btn bs-btn--sm"
                          data-picker={pickerKey}
                          aria-haspopup="listbox"
                          aria-expanded={picker?.kind === pickerKey}
                          onClick={(e) =>
                            setPicker(
                              picker?.kind === pickerKey
                                ? null
                                : { kind: pickerKey, botId: bid, opener: e.currentTarget },
                            )
                          }
                        >
                          {coverageModeLabel(mode)}
                          <CaretDown size={12} aria-hidden="true" />
                        </button>
                        {picker?.kind === pickerKey && (
                          <PickerMenu
                            label={`Coverage for ${bundle.config.name}`}
                            portal
                            hideSearch
                            items={COVERAGE_MODES.map((m) => ({ id: m.id, name: m.label }))}
                            groups={null}
                            selectedId={mode}
                            opener={picker.opener}
                            onChoose={(nextMode) => {
                              setChiefCoverage((prev) => ({ ...prev, [bid]: nextMode }))
                              setPicker(null)
                            }}
                            onClose={() => setPicker(null)}
                          />
                        )}
                      </div>
                    )
                  })}
                </div>
              </div>
            )}

            <div className="bs-chief-instructions">
              <div className="bs-section-head">
                <label className="bs-label" htmlFor="bs-chief-instructions-input">
                  Triage instructions
                </label>
                <div className="bs-row-actions">
                  <button
                    type="button"
                    className="bs-btn bs-btn--sm"
                    disabled={chiefBusy || !api?.ready}
                    onClick={handleResetChiefInstructions}
                  >
                    Reset default
                  </button>
                  <button
                    type="button"
                    className="bs-btn bs-btn--sm bs-btn--primary"
                    disabled={chiefBusy || !api?.ready || !chiefInstructions.trim()}
                    onClick={handleSaveChiefInstructions}
                  >
                    Save instructions
                  </button>
                </div>
              </div>
              <textarea
                id="bs-chief-instructions-input"
                className="bs-textarea"
                rows={3}
                value={chiefInstructions}
                onChange={(e) => setChiefInstructions(e.target.value)}
                placeholder="Tell Chief of Staff what to raise and what to hold back..."
              />
            </div>

            {chiefMessage && (
              <p className="bs-muted bs-caption" role="status">
                {chiefMessage}
              </p>
            )}

            <div className="bs-chief-ledger">
              <div className="bs-section-head">
                <h4>30-day triage ledger</h4>
                <div className="bs-seg" role="group" aria-label="Filter triage ledger">
                  {[
                    { id: 'all', label: 'All' },
                    { id: 'raised', label: 'Raised' },
                    { id: 'held_back', label: 'Held back' },
                  ].map((tab) => (
                    <button
                      key={tab.id}
                      type="button"
                      className={`bs-seg-btn${chiefFilter === tab.id ? ' is-on' : ''}`}
                      aria-pressed={chiefFilter === tab.id}
                      onClick={() => setChiefFilter(tab.id)}
                    >
                      {tab.label}
                    </button>
                  ))}
                </div>
              </div>

              {closedItems.length === 0 ? (
                <p className="bs-empty-line">No Chief of Staff triage entries in the last 30 days.</p>
              ) : (
                <div className="bs-list">
                  {closedItems.map((entry) => (
                    <div key={entry.id} className="bs-row bs-row--compact">
                      <div className="bs-row-main">
                        <div className="bs-row-title-line">
                          <span className="bs-row-title pv">{entry.title}</span>
                          <span className="bs-mono bs-muted">@{entry.bot_id}</span>
                        </div>
                        <p className="bs-row-sub pv">{entry.reason}</p>
                      </div>
                      <span
                        className={`bs-badge ${entry.disposition === 'raised' ? 'bs-badge--accent' : 'bs-badge--muted'}`}
                      >
                        {entry.disposition === 'raised' ? 'Raised' : 'Held back'}
                      </span>
                    </div>
                  ))}
                </div>
              )}
            </div>
          </div>
        )}
      </section>
    </div>
  )
}
