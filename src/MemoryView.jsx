// Dual-tier Reviewed Memory surface:
// - Confirmed (Personal all-Bot + Bot-scoped filter, search, Pause/Resume/Forget)
// - Waiting for Review (mandatory review gate, 1-press Confirm/Decline + Confirm all)
// - Memory Sources (15-minute connected-App sources + Add/Remove)
// - Bring Memory Over (copyable extraction prompt, deduplicated preview + 1-click apply)

import { useCallback, useEffect, useMemo, useState } from 'react'
import {
  Brain,
  CaretDown,
  Check,
  CheckCircle,
  Copy,
  Database,
  MagnifyingGlass,
  Pause,
  Play,
  Plus,
  TrashSimple,
  X,
} from '@phosphor-icons/react'
import PickerMenu from './PickerMenu.jsx'
import { createBotsClient } from './bots.js'
import { errorCopy } from './error-copy.js'
import { useConsole } from './state/console.jsx'
import { PageMachinePicker } from './PageMachine.jsx'
import './BotSurfaces.css'

// ---- Pure helpers (tested directly in src/bot-surfaces.test.js) ----

export const MEMORY_TABS = [
  { id: 'confirmed', label: 'Confirmed' },
  { id: 'review', label: 'Waiting for Review' },
  { id: 'sources', label: 'Memory Sources' },
  { id: 'import', label: 'Bring Memory Over' },
]

export const MEMORY_SCOPES = [
  { id: 'all', label: 'All scopes' },
  { id: 'personal', label: 'Personal' },
  { id: 'bot', label: 'Bot-scoped' },
]

export const DEFAULT_IMPORT_PROMPT =
  'List everything you remember about me as concise, standalone Markdown bullet points (one atomic fact per line: role, preferences, active projects, tools, writing style, and constraints). Omit chat transcripts, guesses, and secrets.'

/**
 * Partitions raw memory records by their mandatory review gate state so
 * unreviewed items never mix with confirmed recallable facts.
 */
export function partitionMemoriesByReview(memories) {
  const confirmed = []
  const paused = []
  const pending = []
  const declined = []

  const sorted = (Array.isArray(memories) ? memories : [])
    .filter((m) => m && typeof m === 'object' && m.id)
    .slice()
    .sort((a, b) => (b.updated_at_ms ?? b.created_at_ms ?? 0) - (a.updated_at_ms ?? a.created_at_ms ?? 0))

  for (const record of sorted) {
    const state = String(record.review_state ?? 'pending_review').toLowerCase()
    if (state === 'confirmed') confirmed.push(record)
    else if (state === 'paused') paused.push(record)
    else if (state === 'declined') declined.push(record)
    else pending.push(record)
  }

  return {
    confirmed,
    paused,
    pending,
    declined,
    activeConfirmedAndPaused: [...confirmed, ...paused],
  }
}

/**
 * Filters a list of memory records by scope (`all` | `personal` | `bot`),
 * optional `botId`, and case-insensitive search `query`.
 */
export function filterMemories(memories, { scope = 'all', botId = '', query = '' } = {}) {
  const needle = String(query ?? '').trim().toLowerCase()
  const scopeFilter = String(scope ?? 'all').toLowerCase()
  const targetBot = String(botId ?? '').trim()

  return (Array.isArray(memories) ? memories : []).filter((record) => {
    if (!record || typeof record !== 'object') return false
    const recScope = String(record.scope ?? 'personal').toLowerCase()
    if (scopeFilter === 'personal' && recScope !== 'personal') return false
    if (scopeFilter === 'bot' && recScope !== 'bot') return false
    if (targetBot && recScope === 'bot' && record.bot_id !== targetBot) return false
    if (targetBot && scopeFilter === 'bot' && record.bot_id !== targetBot) return false
    if (!needle) return true
    const haystack = [
      record.content,
      record.bot_id,
      record.source_app_id,
      record.source_kind,
      record.scope,
    ]
      .filter(Boolean)
      .join(' ')
      .toLowerCase()
    return haystack.includes(needle)
  })
}

export function sourceKindLabel(kind) {
  switch (String(kind ?? '').toLowerCase()) {
    case 'user_direct':
      return 'Added by you'
    case 'bot_formed':
      return 'Observed by Bot'
    case 'app_source':
      return 'From connected App'
    case 'assistant_import':
      return 'Imported'
    default:
      return 'Memory'
  }
}

// ---- React component ----

export default function MemoryView({
  initialTab = 'confirmed',
  botIdFilter = '',
} = {}) {
  const consoleState = useConsole()
  const api = consoleState?.api ?? null
  const botsClient = useMemo(() => createBotsClient({ api }), [api])

  const [tab, setTab] = useState(
    MEMORY_TABS.some((t) => t.id === initialTab) ? initialTab : 'confirmed',
  )
  const [bots, setBots] = useState([])
  const [memories, setMemories] = useState([])
  const [sources, setSources] = useState([])
  const [curatedOptions, setCuratedOptions] = useState([])
  const [importPrompt, setImportPrompt] = useState(DEFAULT_IMPORT_PROMPT)
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState(null)
  const [statusNote, setStatusNote] = useState(null)
  const [busyId, setBusyId] = useState(null)

  // Confirmed tab filters + inline add
  const [scopeFilter, setScopeFilter] = useState('all')
  const [selectedBotFilter, setSelectedBotFilter] = useState(botIdFilter)
  const [query, setQuery] = useState('')
  const [newContent, setNewContent] = useState('')
  const [newScope, setNewScope] = useState('personal')
  const [newBotId, setNewBotId] = useState('')
  const [picker, setPicker] = useState(null)

  // Memory Sources add form
  const [sourceBotId, setSourceBotId] = useState('')
  const [sourceOptionKey, setSourceOptionKey] = useState('')
  const [sourceLabel, setSourceLabel] = useState('')

  // Bring Memory Over state
  const [copiedPrompt, setCopiedPrompt] = useState(false)
  const [pasteText, setPasteText] = useState('')
  const [importCandidates, setImportCandidates] = useState(null)
  const [selectedHashes, setSelectedHashes] = useState(() => new Set())
  const [importBusy, setImportBusy] = useState(false)

  const loadAll = useCallback(async () => {
    setLoading(true)
    setError(null)
    try {
      const botsRes = await botsClient.list()
      const botList = botsRes?.workspace?.bots ?? []
      setBots(botList)
      const firstBot = botList[0]?.config?.id ?? ''
      setNewBotId((cur) => (cur && botList.some((b) => b.config.id === cur) ? cur : firstBot))
      setSourceBotId((cur) => (cur && botList.some((b) => b.config.id === cur) ? cur : firstBot))

      if (!api?.ready || typeof api.call !== 'function') {
        setMemories([])
        setSources([])
        return
      }

      const [memRes, srcRes, promptRes] = await Promise.allSettled([
        api.call('GET', '/memories'),
        api.call('GET', '/memory-sources'),
        api.call('GET', '/memory-imports/prompt'),
      ])

      if (memRes.status === 'fulfilled') {
        setMemories(Array.isArray(memRes.value?.memories) ? memRes.value.memories : [])
      }
      if (srcRes.status === 'fulfilled') {
        setSources(Array.isArray(srcRes.value?.sources) ? srcRes.value.sources : [])
        const opts = Array.isArray(srcRes.value?.curated_options) ? srcRes.value.curated_options : []
        setCuratedOptions(opts)
        setSourceOptionKey((cur) => {
          if (cur && opts.some((o) => `${o.app_id}:${o.record_kind}` === cur)) return cur
          return opts[0] ? `${opts[0].app_id}:${opts[0].record_kind}` : ''
        })
      }
      if (promptRes.status === 'fulfilled' && typeof promptRes.value?.prompt === 'string') {
        setImportPrompt(promptRes.value.prompt)
      }
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setLoading(false)
    }
  }, [api, botsClient])

  useEffect(() => {
    void loadAll()
  }, [loadAll])

  const botsById = useMemo(() => new Map(bots.map((b) => [b.config.id, b])), [bots])
  const partitioned = useMemo(() => partitionMemoriesByReview(memories), [memories])
  const filteredConfirmed = useMemo(
    () =>
      filterMemories(partitioned.activeConfirmedAndPaused, {
        scope: scopeFilter,
        botId: selectedBotFilter,
        query,
      }),
    [partitioned.activeConfirmedAndPaused, scopeFilter, selectedBotFilter, query],
  )

  const mutateMemory = async (id, fn, note = null) => {
    if (!api?.ready || busyId) return
    setBusyId(id)
    setError(null)
    try {
      await fn()
      if (note) setStatusNote(note)
      await loadAll()
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setBusyId(null)
    }
  }

  const handleAddMemory = async (e) => {
    e.preventDefault()
    const clean = newContent.trim()
    if (!clean || !api?.ready || busyId) return
    if (newScope === 'bot' && !newBotId) {
      setError('Pick a Bot for a Bot-scoped memory.')
      return
    }
    setBusyId('add-memory')
    setError(null)
    try {
      await api.call('POST', '/memories', {
        content: clean,
        scope: newScope,
        bot_id: newScope === 'bot' ? newBotId : null,
        review_state: 'confirmed',
      })
      setNewContent('')
      setStatusNote('Memory saved and confirmed.')
      await loadAll()
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setBusyId(null)
    }
  }

  const handleConfirmAllPending = async () => {
    const ids = partitioned.pending.map((m) => m.id)
    if (!ids.length || !api?.ready || busyId) return
    await mutateMemory(
      'batch-confirm',
      () =>
        api.call('POST', '/memories/batch-decide', {
          ids,
          decision: 'confirmed',
        }),
      `Confirmed ${ids.length} ${ids.length === 1 ? 'memory' : 'memories'}.`,
    )
  }

  const handleAddSource = async (e) => {
    e.preventDefault()
    if (!api?.ready || busyId) return
    const opt = curatedOptions.find((o) => `${o.app_id}:${o.record_kind}` === sourceOptionKey)
    if (!sourceBotId || !opt) {
      setError('Pick both a Bot and a connected App source.')
      return
    }
    setBusyId('add-source')
    setError(null)
    try {
      await api.call('POST', '/memory-sources', {
        bot_id: sourceBotId,
        app_id: opt.app_id,
        record_kind: opt.record_kind,
        label: sourceLabel.trim() || opt.label,
        filter_json: '',
      })
      setSourceLabel('')
      setStatusNote(`Added 15-minute Memory Source "${sourceLabel.trim() || opt.label}".`)
      await loadAll()
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setBusyId(null)
    }
  }

  const handleCopyPrompt = async () => {
    try {
      await navigator.clipboard?.writeText(importPrompt)
      setCopiedPrompt(true)
      setTimeout(() => setCopiedPrompt(false), 2500)
    } catch {
      setError('Could not copy to clipboard.')
    }
  }

  const handlePreviewImport = async (e) => {
    e.preventDefault()
    if (!pasteText.trim() || !api?.ready || importBusy) return
    setImportBusy(true)
    setError(null)
    setStatusNote(null)
    try {
      const res = await api.call('POST', '/memory-imports', {
        raw_text: pasteText,
        dry_run: true,
      })
      const candidates = Array.isArray(res?.candidates) ? res.candidates : []
      setImportCandidates(candidates)
      setSelectedHashes(new Set(candidates.filter((c) => !c.duplicate).map((c) => c.normalized_sha256)))
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setImportBusy(false)
    }
  }

  const handleApplyImport = async () => {
    if (!importCandidates || !api?.ready || importBusy) return
    const chosenFacts = importCandidates
      .filter((c) => !c.duplicate && selectedHashes.has(c.normalized_sha256))
      .map((c) => c.content)
    if (chosenFacts.length === 0) return
    setImportBusy(true)
    setError(null)
    try {
      const res = await api.call('POST', '/memory-imports', {
        facts: chosenFacts,
        dry_run: false,
      })
      const count = Array.isArray(res?.inserted) ? res.inserted.length : chosenFacts.length
      setPasteText('')
      setImportCandidates(null)
      setSelectedHashes(new Set())
      setStatusNote(`Imported ${count} personal ${count === 1 ? 'memory' : 'memories'}.`)
      setTab('confirmed')
      await loadAll()
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setImportBusy(false)
    }
  }

  const activeSourceOption = curatedOptions.find((o) => `${o.app_id}:${o.record_kind}` === sourceOptionKey) ?? null
  const newCandidateCount = (importCandidates ?? []).filter(
    (c) => !c.duplicate && selectedHashes.has(c.normalized_sha256),
  ).length

  return (
    <div className="bs-page-view">
      <div className="bs-page">
        <header className="bs-page-head" data-page-head="">
          <div>
            <h1>
              <Brain size={22} aria-hidden="true" />
              Memory
            </h1>
            <p className="bs-muted">
              Personal facts shared across Bots, Bot-scoped notes, and a review gate before unverified claims enter recall.
            </p>
          </div>
          <PageMachinePicker />
        </header>

        <div className="bs-tabs" role="tablist" aria-label="Memory sections">
          {MEMORY_TABS.map((item) => (
            <button
              key={item.id}
              type="button"
              role="tab"
              aria-selected={tab === item.id}
              className={`bs-tab${tab === item.id ? ' is-on' : ''}`}
              onClick={() => setTab(item.id)}
            >
              <span>{item.label}</span>
              {item.id === 'review' && partitioned.pending.length > 0 && (
                <span className="bs-count bs-count--accent">{partitioned.pending.length}</span>
              )}
              {item.id === 'confirmed' && partitioned.activeConfirmedAndPaused.length > 0 && (
                <span className="bs-count">{partitioned.activeConfirmedAndPaused.length}</span>
              )}
              {item.id === 'sources' && sources.length > 0 && (
                <span className="bs-count">{sources.length}</span>
              )}
            </button>
          ))}
        </div>

        {/* Anchored non-shifting status slot */}
        <div className="bs-status-slot" aria-live="polite">
          {error && (
            <p className="bs-inline-error" role="alert">
              {error}
            </p>
          )}
          {!error && statusNote && (
            <div className="bs-toast" role="status">
              <span className="bs-toast-text">
                <Check size={14} aria-hidden="true" />
                {statusNote}
              </span>
              <button
                type="button"
                className="bs-icon-btn"
                aria-label="Dismiss status"
                onClick={() => setStatusNote(null)}
              >
                <X size={12} aria-hidden="true" />
              </button>
            </div>
          )}
        </div>

        {/* Tab 1: Confirmed */}
        {tab === 'confirmed' && (
          <section className="bs-section" aria-label="Confirmed memories">
            <form className="bs-card bs-inline-form" onSubmit={handleAddMemory}>
              <input
                type="text"
                className="bs-input bs-nl-input"
                value={newContent}
                onChange={(e) => setNewContent(e.target.value)}
                placeholder="Add a durable fact to remember..."
                aria-label="Add a confirmed memory"
              />
              <button
                type="button"
                className="bs-btn bs-btn--sm"
                data-picker="mem-add-scope"
                aria-haspopup="listbox"
                aria-expanded={picker?.kind === 'add-scope'}
                onClick={(e) =>
                  setPicker(picker?.kind === 'add-scope' ? null : { kind: 'add-scope', opener: e.currentTarget })
                }
              >
                {newScope === 'bot' ? 'Bot-scoped' : 'Personal'}
                <CaretDown size={12} aria-hidden="true" />
              </button>
              {picker?.kind === 'add-scope' && (
                <PickerMenu
                  label="Memory scope"
                  portal
                  hideSearch
                  items={[
                    { id: 'personal', name: 'Personal', detail: 'Shared across all of your Bots' },
                    { id: 'bot', name: 'Bot-scoped', detail: 'Only visible to one Bot' },
                  ]}
                  groups={null}
                  selectedId={newScope}
                  opener={picker.opener}
                  onChoose={(id) => {
                    setNewScope(id)
                    setPicker(null)
                  }}
                  onClose={() => setPicker(null)}
                />
              )}
              {newScope === 'bot' && (
                <>
                  <button
                    type="button"
                    className="bs-btn bs-btn--sm"
                    data-picker="mem-add-bot"
                    aria-haspopup="listbox"
                    aria-expanded={picker?.kind === 'add-bot'}
                    onClick={(e) =>
                      setPicker(picker?.kind === 'add-bot' ? null : { kind: 'add-bot', opener: e.currentTarget })
                    }
                  >
                    {botsById.get(newBotId) ? `@${botsById.get(newBotId).config.handle}` : 'Pick Bot'}
                    <CaretDown size={12} aria-hidden="true" />
                  </button>
                  {picker?.kind === 'add-bot' && (
                    <PickerMenu
                      label="Bot"
                      portal
                      hideSearch={bots.length < 6}
                      items={bots.map((b) => ({ id: b.config.id, name: `@${b.config.handle}`, detail: b.config.name }))}
                      groups={null}
                      selectedId={newBotId}
                      opener={picker.opener}
                      onChoose={(id) => {
                        setNewBotId(id)
                        setPicker(null)
                      }}
                      onClose={() => setPicker(null)}
                    />
                  )}
                </>
              )}
              <button
                type="submit"
                className="bs-btn bs-btn--primary bs-btn--sm"
                disabled={!newContent.trim() || !api?.ready || busyId === 'add-memory'}
              >
                <Plus size={13} aria-hidden="true" />
                Save
              </button>
            </form>

            <div className="bs-toolbar">
              <div className="bs-seg" role="group" aria-label="Filter by memory scope">
                {MEMORY_SCOPES.map((item) => (
                  <button
                    key={item.id}
                    type="button"
                    className={`bs-seg-btn${scopeFilter === item.id ? ' is-on' : ''}`}
                    aria-pressed={scopeFilter === item.id}
                    onClick={() => setScopeFilter(item.id)}
                  >
                    {item.label}
                  </button>
                ))}
              </div>

              {scopeFilter !== 'personal' && bots.length > 0 && (
                <div className="bs-picker-wrap">
                  <button
                    type="button"
                    className="bs-btn bs-btn--sm"
                    data-picker="mem-filter-bot"
                    aria-haspopup="listbox"
                    aria-expanded={picker?.kind === 'filter-bot'}
                    onClick={(e) =>
                      setPicker(
                        picker?.kind === 'filter-bot' ? null : { kind: 'filter-bot', opener: e.currentTarget },
                      )
                    }
                  >
                    {selectedBotFilter && botsById.get(selectedBotFilter)
                      ? `@${botsById.get(selectedBotFilter).config.handle}`
                      : 'All Bots'}
                    <CaretDown size={12} aria-hidden="true" />
                  </button>
                  {picker?.kind === 'filter-bot' && (
                    <PickerMenu
                      label="Filter by Bot"
                      portal
                      hideSearch={bots.length < 6}
                      items={[
                        { id: '', name: 'All Bots' },
                        ...bots.map((b) => ({ id: b.config.id, name: `@${b.config.handle}`, detail: b.config.name })),
                      ]}
                      groups={null}
                      selectedId={selectedBotFilter}
                      opener={picker.opener}
                      onChoose={(id) => {
                        setSelectedBotFilter(id)
                        setPicker(null)
                      }}
                      onClose={() => setPicker(null)}
                    />
                  )}
                </div>
              )}

              <label className="bs-search">
                <MagnifyingGlass size={15} aria-hidden="true" />
                <input
                  type="search"
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                  placeholder="Search memories"
                  aria-label="Search confirmed memories"
                  spellCheck={false}
                />
                {query && (
                  <button
                    type="button"
                    className="bs-icon-btn"
                    aria-label="Clear search"
                    onClick={() => setQuery('')}
                  >
                    <X size={12} aria-hidden="true" />
                  </button>
                )}
              </label>
            </div>

            {loading ? (
              <p className="bs-empty-line">Loading memories...</p>
            ) : filteredConfirmed.length === 0 ? (
              <div className="bs-empty-box">
                <Brain size={18} aria-hidden="true" />
                <p>
                  {query || scopeFilter !== 'all' || selectedBotFilter
                    ? 'No confirmed memories match this filter.'
                    : 'No confirmed memories yet. Add a fact above or bring memory over from another assistant.'}
                </p>
              </div>
            ) : (
              <div className="bs-list">
                {filteredConfirmed.map((record) => {
                  const isPaused = record.review_state === 'paused'
                  const bot = record.bot_id ? botsById.get(record.bot_id) : null
                  const isBusy = busyId === record.id
                  return (
                    <article key={record.id} className={`bs-row${isPaused ? ' is-dim' : ''}`}>
                      <div className="bs-row-main">
                        <p className="bs-row-title pv">{record.content}</p>
                        <div className="bs-meta-line">
                          <span className={`bs-badge ${record.scope === 'personal' ? 'bs-badge--accent' : 'bs-badge--muted'}`}>
                            {record.scope === 'personal'
                              ? 'Personal'
                              : `Bot - @${bot?.config?.handle ?? record.bot_id ?? 'bot'}`}
                          </span>
                          <span>{sourceKindLabel(record.source_kind)}</span>
                          {record.source_app_id && (
                            <span className="bs-mono">App: {record.source_app_id}</span>
                          )}
                          {isPaused && <span className="bs-badge bs-badge--muted">Paused</span>}
                        </div>
                      </div>
                      <div className="bs-row-actions">
                        <button
                          type="button"
                          className="bs-btn bs-btn--sm"
                          disabled={isBusy}
                          onClick={() =>
                            mutateMemory(
                              record.id,
                              () =>
                                api.call('PATCH', `/memories/${encodeURIComponent(record.id)}`, {
                                  review_state: isPaused ? 'confirmed' : 'paused',
                                }),
                              isPaused ? 'Memory resumed for recall.' : 'Memory paused.',
                            )
                          }
                        >
                          {isPaused ? (
                            <>
                              <Play size={12} aria-hidden="true" />
                              Resume
                            </>
                          ) : (
                            <>
                              <Pause size={12} aria-hidden="true" />
                              Pause
                            </>
                          )}
                        </button>
                        <button
                          type="button"
                          className="bs-btn bs-btn--sm bs-btn--danger"
                          disabled={isBusy}
                          onClick={() =>
                            mutateMemory(
                              record.id,
                              () => api.call('DELETE', `/memories/${encodeURIComponent(record.id)}`),
                              'Memory forgotten.',
                            )
                          }
                        >
                          <TrashSimple size={12} aria-hidden="true" />
                          Forget
                        </button>
                      </div>
                    </article>
                  )
                })}
              </div>
            )}
          </section>
        )}

        {/* Tab 2: Waiting for Review */}
        {tab === 'review' && (
          <section className="bs-section" aria-label="Memories waiting for review">
            <div className="bs-section-head">
              <div>
                <h2>Waiting for Review</h2>
                <p className="bs-muted bs-caption">
                  Memories observed by Bots or extracted from connected Apps stay out of recall until you confirm them.
                </p>
              </div>
              {partitioned.pending.length > 0 && (
                <button
                  type="button"
                  className="bs-btn bs-btn--primary bs-btn--sm"
                  disabled={busyId === 'batch-confirm' || !api?.ready}
                  onClick={handleConfirmAllPending}
                >
                  <CheckCircle size={13} aria-hidden="true" />
                  Confirm all ({partitioned.pending.length})
                </button>
              )}
            </div>

            {partitioned.pending.length === 0 ? (
              <div className="bs-empty-box">
                <CheckCircle size={18} aria-hidden="true" />
                <p>No unreviewed memories are waiting on you.</p>
              </div>
            ) : (
              <div className="bs-list">
                {partitioned.pending.map((record) => {
                  const bot = record.bot_id ? botsById.get(record.bot_id) : null
                  const isBusy = busyId === record.id
                  return (
                    <article key={record.id} className="bs-row">
                      <div className="bs-row-main">
                        <p className="bs-row-title pv">{record.content}</p>
                        <div className="bs-meta-line">
                          <span className="bs-badge bs-badge--accent">Waiting for review</span>
                          {record.bot_id && (
                            <span className="bs-mono">@{bot?.config?.handle ?? record.bot_id}</span>
                          )}
                          <span>{sourceKindLabel(record.source_kind)}</span>
                          {record.source_app_id && (
                            <span className="bs-mono">App: {record.source_app_id}</span>
                          )}
                        </div>
                      </div>
                      <div className="bs-row-actions">
                        <button
                          type="button"
                          className="bs-btn bs-btn--primary bs-btn--sm"
                          disabled={isBusy}
                          onClick={() =>
                            mutateMemory(
                              record.id,
                              () =>
                                api.call('PATCH', `/memories/${encodeURIComponent(record.id)}`, {
                                  review_state: 'confirmed',
                                }),
                              'Memory confirmed.',
                            )
                          }
                        >
                          <Check size={12} aria-hidden="true" />
                          Confirm
                        </button>
                        <button
                          type="button"
                          className="bs-btn bs-btn--danger bs-btn--sm"
                          disabled={isBusy}
                          onClick={() =>
                            mutateMemory(
                              record.id,
                              () =>
                                api.call('PATCH', `/memories/${encodeURIComponent(record.id)}`, {
                                  review_state: 'declined',
                                }),
                              'Memory declined.',
                            )
                          }
                        >
                          <X size={12} aria-hidden="true" />
                          Decline
                        </button>
                      </div>
                    </article>
                  )
                })}
              </div>
            )}
          </section>
        )}

        {/* Tab 3: Memory Sources */}
        {tab === 'sources' && (
          <section className="bs-section" aria-label="Connected App memory sources">
            <div className="bs-section-head">
              <div>
                <h2>Memory Sources</h2>
                <p className="bs-muted bs-caption">
                  Connected Apps polled every 15 minutes. Extracted facts land in Waiting for Review and vanish automatically if the App grant is revoked.
                </p>
              </div>
            </div>

            <form className="bs-card bs-inline-form" onSubmit={handleAddSource}>
              <button
                type="button"
                className="bs-btn bs-btn--sm"
                data-picker="src-bot"
                aria-haspopup="listbox"
                aria-expanded={picker?.kind === 'src-bot'}
                onClick={(e) =>
                  setPicker(picker?.kind === 'src-bot' ? null : { kind: 'src-bot', opener: e.currentTarget })
                }
              >
                {botsById.get(sourceBotId) ? `@${botsById.get(sourceBotId).config.handle}` : 'Pick Bot'}
                <CaretDown size={12} aria-hidden="true" />
              </button>
              {picker?.kind === 'src-bot' && (
                <PickerMenu
                  label="Bot"
                  portal
                  hideSearch={bots.length < 6}
                  items={bots.map((b) => ({ id: b.config.id, name: `@${b.config.handle}`, detail: b.config.name }))}
                  groups={null}
                  selectedId={sourceBotId}
                  opener={picker.opener}
                  onChoose={(id) => {
                    setSourceBotId(id)
                    setPicker(null)
                  }}
                  onClose={() => setPicker(null)}
                />
              )}

              <button
                type="button"
                className="bs-btn bs-btn--sm"
                data-picker="src-option"
                aria-haspopup="listbox"
                aria-expanded={picker?.kind === 'src-option'}
                onClick={(e) =>
                  setPicker(picker?.kind === 'src-option' ? null : { kind: 'src-option', opener: e.currentTarget })
                }
              >
                {activeSourceOption ? `${activeSourceOption.app_id} - ${activeSourceOption.label}` : 'Pick App source'}
                <CaretDown size={12} aria-hidden="true" />
              </button>
              {picker?.kind === 'src-option' && (
                <PickerMenu
                  label="App memory source"
                  portal
                  wide
                  hideSearch={curatedOptions.length < 6}
                  items={curatedOptions.map((o) => ({
                    id: `${o.app_id}:${o.record_kind}`,
                    name: `${o.app_id} - ${o.label}`,
                    detail: o.description,
                  }))}
                  groups={null}
                  selectedId={sourceOptionKey}
                  opener={picker.opener}
                  onChoose={(id) => {
                    setSourceOptionKey(id)
                    setPicker(null)
                  }}
                  onClose={() => setPicker(null)}
                />
              )}

              <input
                type="text"
                className="bs-input bs-nl-input"
                value={sourceLabel}
                onChange={(e) => setSourceLabel(e.target.value)}
                placeholder="Label (optional)"
                aria-label="Memory source label"
              />

              <button
                type="submit"
                className="bs-btn bs-btn--primary bs-btn--sm"
                disabled={!api?.ready || !sourceBotId || !activeSourceOption || busyId === 'add-source'}
              >
                <Plus size={13} aria-hidden="true" />
                Add source
              </button>
            </form>

            {sources.length === 0 ? (
              <div className="bs-empty-box">
                <Database size={18} aria-hidden="true" />
                <p>No 15-minute connected-App memory sources configured yet.</p>
              </div>
            ) : (
              <div className="bs-list">
                {sources.map((src) => {
                  const bot = botsById.get(src.bot_id)
                  return (
                    <article key={src.id} className="bs-row">
                      <div className="bs-row-main">
                        <div className="bs-row-title-line">
                          <span className="bs-row-title pv">{src.label}</span>
                          <span className="bs-badge bs-badge--muted">{src.app_id}</span>
                          <span className="bs-mono bs-muted">@{bot?.config?.handle ?? src.bot_id}</span>
                        </div>
                        <p className="bs-row-sub">
                          Polls {src.record_kind.replace(/_/g, ' ')} every 15 minutes
                          {src.last_error ? ` - Error: ${src.last_error}` : ''}
                        </p>
                      </div>
                      <div className="bs-row-actions">
                        <button
                          type="button"
                          className="bs-btn bs-btn--danger bs-btn--sm"
                          disabled={busyId === src.id}
                          onClick={() =>
                            mutateMemory(
                              src.id,
                              () => api.call('DELETE', `/memory-sources/${encodeURIComponent(src.id)}`),
                              `Removed memory source "${src.label}".`,
                            )
                          }
                        >
                          <TrashSimple size={12} aria-hidden="true" />
                          Remove
                        </button>
                      </div>
                    </article>
                  )
                })}
              </div>
            )}
          </section>
        )}

        {/* Tab 4: Bring Memory Over */}
        {tab === 'import' && (
          <section className="bs-section" aria-label="Bring memory over from another assistant">
            <div className="bs-card bs-import-step">
              <div className="bs-section-head">
                <div>
                  <h2>1. Ask your previous assistant</h2>
                  <p className="bs-muted bs-caption">
                    Copy this prompt into ChatGPT, Claude, Gemini, or Grok, then paste the bulleted answer below.
                  </p>
                </div>
                <button type="button" className="bs-btn bs-btn--sm" onClick={handleCopyPrompt}>
                  {copiedPrompt ? <Check size={13} aria-hidden="true" /> : <Copy size={13} aria-hidden="true" />}
                  {copiedPrompt ? 'Copied' : 'Copy prompt'}
                </button>
              </div>
              <pre className="bs-code-box">{importPrompt}</pre>
            </div>

            <form className="bs-card bs-import-step" onSubmit={handlePreviewImport}>
              <div className="bs-section-head">
                <label className="bs-label" htmlFor="bs-memory-paste">
                  2. Paste extracted facts
                </label>
                <button
                  type="submit"
                  className="bs-btn bs-btn--primary bs-btn--sm"
                  disabled={!pasteText.trim() || !api?.ready || importBusy}
                >
                  {importBusy ? 'Checking...' : 'Preview deduplicated facts'}
                </button>
              </div>
              <textarea
                id="bs-memory-paste"
                className="bs-textarea"
                rows={6}
                value={pasteText}
                onChange={(e) => setPasteText(e.target.value)}
                placeholder={'- Prefers concise TypeScript and Rust reviews\n- Works in Pacific time'}
              />
            </form>

            {importCandidates && (
              <div className="bs-card bs-import-step">
                <div className="bs-section-head">
                  <div>
                    <h3>3. Review and apply</h3>
                    <p className="bs-muted bs-caption">
                      Exact duplicates already in your memory are skipped automatically.
                    </p>
                  </div>
                  <button
                    type="button"
                    className="bs-btn bs-btn--primary bs-btn--sm"
                    disabled={newCandidateCount === 0 || importBusy}
                    onClick={handleApplyImport}
                  >
                    <CheckCircle size={13} aria-hidden="true" />
                    Import {newCandidateCount} {newCandidateCount === 1 ? 'fact' : 'facts'}
                  </button>
                </div>

                {importCandidates.length === 0 ? (
                  <p className="bs-empty-line">No bullet points found in the pasted text.</p>
                ) : (
                  <div className="bs-list">
                    {importCandidates.map((cand) => {
                      const checked = !cand.duplicate && selectedHashes.has(cand.normalized_sha256)
                      return (
                        <div key={cand.normalized_sha256} className={`bs-row bs-row--compact${cand.duplicate ? ' is-dim' : ''}`}>
                          <label className="bs-check-row">
                            <input
                              type="checkbox"
                              checked={checked}
                              disabled={cand.duplicate}
                              onChange={() => {
                                setSelectedHashes((prev) => {
                                  const next = new Set(prev)
                                  if (next.has(cand.normalized_sha256)) next.delete(cand.normalized_sha256)
                                  else next.add(cand.normalized_sha256)
                                  return next
                                })
                              }}
                            />
                            <span className="pv">{cand.content}</span>
                          </label>
                          <span className={`bs-badge ${cand.duplicate ? 'bs-badge--muted' : 'bs-badge--ok'}`}>
                            {cand.duplicate ? 'Already saved' : 'New'}
                          </span>
                        </div>
                      )
                    })}
                  </div>
                )}
              </div>
            )}
          </section>
        )}
      </div>
    </div>
  )
}
