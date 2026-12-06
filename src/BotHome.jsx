// Bot home surface: identity bar, Safety Guard precedence summary, and three
// panels beside the sidebar list:
//   1. Needs You (with quick-reply chips + inline custom reply)
//   2. In Progress / Waiting
//   3. Automations & Suggestions

import { useMemo, useState } from 'react'
import {
  ArrowCounterClockwise,
  Bell,
  Brain,
  Check,
  Clock,
  FileText,
  PaperPlaneTilt,
  Pause,
  PencilSimple,
  Play,
  Plugs,
  PushPin,
  PushPinSlash,
  ShieldCheck,
  Sparkle,
  TrashSimple,
  Warning,
  X,
} from '@phosphor-icons/react'
import Toggle from './Toggle.jsx'
import { HarnessMark } from './brand-marks.jsx'
import {
  GUARD_ACTIONS,
  GUARD_PRECEDENCE,
  connectorLabel,
  listMemorySnapshots,
  memoryModeLabel,
  partitionBotThreads,
  permissionModeLabel,
  requiresExternalExposureWarning,
} from './bots.js'
import { harnessLabel } from './harness-names.js'
import { relativeTime } from './relative-time.js'
import { armRow, clearRow, rowIsArmed } from './row-confirm.js'

const DEFAULT_QUICK_REPLIES = ['Approve', 'Ask for details', 'Hold']

function formatStamp(ms) {
  if (!ms || !Number.isFinite(ms) || ms <= 0) return null
  return relativeTime(ms)
}

function previewSnippet(text, maxLines = 4) {
  const clean = String(text ?? '').trim()
  if (!clean) return '(Empty)'
  const lines = clean.split('\n').slice(0, maxLines)
  return lines.join('\n')
}

export default function BotHome({
  bot,
  pinned = false,
  harnesses = [],
  source = 'local-fallback',
  onTogglePin,
  onTogglePause,
  onEdit,
  onDelete,
  onReplyThread,
  onCloseThread,
  onToggleAutomation,
  onPromoteSuggestion,
  onDismissSuggestion,
  onUndoMemory,
  onStartChat = null,
}) {
  const [replyDrafts, setReplyDrafts] = useState({})
  const [armedDelete, setArmedDelete] = useState(null)
  const [guardOpen, setGuardOpen] = useState(false)

  const config = bot.config
  const { needsYou, active, closed } = useMemo(() => partitionBotThreads(bot.threads), [bot.threads])
  const snapshots = useMemo(() => listMemorySnapshots(bot.memory_history), [bot.memory_history])
  const enabledConnectors = useMemo(
    () => (bot.connectors?.connectors ?? []).filter((entry) => entry.enabled),
    [bot.connectors],
  )
  const showExposureWarning =
    requiresExternalExposureWarning(config.permission_mode) && enabledConnectors.length > 0
  const isActive = config.enabled && !config.paused
  const appName = harnessLabel(config.harness_id, harnesses) || config.harness_id
  const armed = rowIsArmed(armedDelete, config.id)

  const submitReply = (threadId, text) => {
    const clean = String(text ?? '').trim()
    if (!clean) return
    onReplyThread(config.id, threadId, clean)
    const next = { ...replyDrafts }
    delete next[threadId]
    setReplyDrafts(next)
  }

  return (
    <div className="bt-home">
      <header className="bt-home-head">
        <div className="bt-home-ident">
          <span className="bt-avatar bt-avatar--lg" aria-hidden="true">
            {config.avatar || config.name.slice(0, 2).toUpperCase()}
          </span>
          <div className="bt-home-titles">
            <div className="bt-home-title-row">
              <h1 className="pv">{config.name}</h1>
              <span className="bt-handle">@{config.handle}</span>
              <span className={`bt-status-pill${isActive ? ' is-active' : ' is-paused'}`}>
                <span className="bt-dot" aria-hidden="true" />
                {!config.enabled ? 'Disabled' : config.paused ? 'Paused' : 'Active'}
              </span>
            </div>
            <div className="bt-home-meta">
              <span className="bt-meta-item">
                {config.harness_id && <HarnessMark harness={config.harness_id} size={13} />}
                <span>{appName}</span>
              </span>
              <span className="bt-meta-sep" aria-hidden="true">/</span>
              <span className="bt-meta-item">{permissionModeLabel(config.permission_mode)}</span>
              <span className="bt-meta-sep" aria-hidden="true">/</span>
              <span className="bt-meta-item">{memoryModeLabel(config.memory_mode)}</span>
              {enabledConnectors.length > 0 && (
                <>
                  <span className="bt-meta-sep" aria-hidden="true">/</span>
                  <span className="bt-meta-item">
                    {enabledConnectors.map((c) => connectorLabel(c.kind)).join(', ')}
                  </span>
                </>
              )}
            </div>
          </div>
        </div>

        <div className="bt-home-actions">
          {onStartChat && (
            <button type="button" className="bt-btn bt-btn--primary" onClick={() => onStartChat(bot)}>
              Open chat
            </button>
          )}
          <button type="button" className="bt-btn" onClick={() => onEdit('soul')}>
            <PencilSimple size={13} aria-hidden="true" />
            Configure
          </button>
          <button
            type="button"
            className="bt-btn"
            onClick={() => onTogglePause(config.id)}
            title={config.paused ? 'Resume scheduled bot activity' : 'Pause scheduled bot activity'}
          >
            {config.paused ? <Play size={13} aria-hidden="true" /> : <Pause size={13} aria-hidden="true" />}
            {config.paused ? 'Resume' : 'Pause'}
          </button>
          <button
            type="button"
            className="bt-icon-btn"
            onClick={() => onTogglePin(config.id)}
            title={pinned ? 'Unpin bot' : 'Pin bot'}
            aria-label={pinned ? `Unpin ${config.name}` : `Pin ${config.name}`}
            aria-pressed={pinned}
          >
            {pinned ? <PushPinSlash size={15} /> : <PushPin size={15} />}
          </button>
          {armed ? (
            <button
              type="button"
              className="bt-btn bt-btn--danger"
              autoFocus
              onBlur={() => setArmedDelete(clearRow())}
              onKeyDown={(e) => {
                if (e.key === 'Escape') {
                  e.preventDefault()
                  setArmedDelete(clearRow())
                }
              }}
              onClick={() => {
                setArmedDelete(clearRow())
                onDelete(config.id)
              }}
            >
              Delete?
            </button>
          ) : (
            <button
              type="button"
              className="bt-icon-btn bt-icon-btn--danger"
              onClick={() => setArmedDelete(armRow(armedDelete, config.id))}
              title="Delete bot"
              aria-label={`Delete ${config.name}`}
            >
              <TrashSimple size={15} />
            </button>
          )}
        </div>
      </header>

      {source === 'local-fallback' && (
        <p className="bt-notice" role="status">
          Drafts are saved locally in this window while daemon bot routes are not mounted yet.
          Connector fields store OS keychain reference ids only.
        </p>
      )}

      {showExposureWarning && (
        <div className="bt-alert" role="alert">
          <Warning size={15} aria-hidden="true" />
          <span>
            Full access is active alongside {enabledConnectors.length}{' '}
            {enabledConnectors.length === 1 ? 'external connector' : 'external connectors'}. Review
            your &quot;Who can ask&quot; allowlist and switch to Ask for approval unless broad
            access is intentional.
          </span>
        </div>
      )}

      <div className="bt-guard-strip">
        <button
          type="button"
          className="bt-guard-toggle"
          aria-expanded={guardOpen}
          onClick={() => setGuardOpen((open) => !open)}
        >
          <ShieldCheck size={14} aria-hidden="true" />
          <span>Safety Guard active</span>
          <span className="bt-guard-order">
            Deny &gt; High-risk &gt; Lasting-only &gt; Allow &gt; Ask
          </span>
        </button>
        {guardOpen && (
          <ol className="bt-guard-list">
            {GUARD_PRECEDENCE.map((tier) => {
              const meta = GUARD_ACTIONS[tier.action]
              return (
                <li key={tier.id}>
                  <span className={`bt-guard-badge bt-guard-badge--${meta.tone}`}>{meta.label}</span>
                  <strong>{tier.label}</strong>
                  <span>{tier.note}</span>
                </li>
              )
            })}
          </ol>
        )}
      </div>

      <div className="bt-panels" role="region" aria-label="Bot activity panels">
        {/* Panel 1: Needs You */}
        <section className="bt-panel bt-panel--needs" aria-label={`Needs You, ${needsYou.length}`}>
          <header className="bt-panel-head">
            <div className="bt-panel-title">
              <Bell size={14} aria-hidden="true" />
              <h2>Needs You</h2>
            </div>
            <span className={`bt-count${needsYou.length > 0 ? ' is-accent' : ''}`}>
              {needsYou.length}
            </span>
          </header>
          <div className="bt-panel-body">
            {needsYou.length === 0 ? (
              <p className="bt-empty-panel">
                Nothing waiting on you. Approvals, Safety Guard prompts, and questions land here
                oldest first.
              </p>
            ) : (
              needsYou.map((thread) => {
                const replies =
                  Array.isArray(thread.quick_replies) && thread.quick_replies.length > 0
                    ? thread.quick_replies
                    : DEFAULT_QUICK_REPLIES
                const guardMeta = thread.guard_action ? GUARD_ACTIONS[thread.guard_action] : null
                const draft = replyDrafts[thread.id] ?? ''
                const stamp = formatStamp(thread.updated_at)
                return (
                  <article key={thread.id} className="bt-card bt-card--needs">
                    <div className="bt-card-head">
                      <span className="bt-card-title pv">{thread.title}</span>
                      <button
                        type="button"
                        className="bt-icon-btn"
                        title="Mark closed"
                        aria-label={`Close ${thread.title}`}
                        onClick={() => onCloseThread(config.id, thread.id)}
                      >
                        <X size={12} />
                      </button>
                    </div>
                    {thread.summary && <p className="bt-card-copy pv">{thread.summary}</p>}
                    <div className="bt-card-meta">
                      {guardMeta && (
                        <span className={`bt-guard-badge bt-guard-badge--${guardMeta.tone}`}>
                          {guardMeta.label}
                        </span>
                      )}
                      {thread.connector && (
                        <span className="bt-chip">{connectorLabel(thread.connector)}</span>
                      )}
                      {thread.requester && (
                        <span className="bt-chip pv">by {thread.requester}</span>
                      )}
                      {stamp && <span className="bt-time">{stamp}</span>}
                    </div>
                    <div className="bt-quick-chips" role="group" aria-label="Quick replies">
                      {replies.map((label) => (
                        <button
                          key={label}
                          type="button"
                          className="bt-reply-chip"
                          onClick={() => submitReply(thread.id, label)}
                        >
                          {label}
                        </button>
                      ))}
                    </div>
                    <form
                      className="bt-reply-form"
                      onSubmit={(e) => {
                        e.preventDefault()
                        submitReply(thread.id, draft)
                      }}
                    >
                      <input
                        type="text"
                        value={draft}
                        onChange={(e) =>
                          setReplyDrafts({ ...replyDrafts, [thread.id]: e.target.value })
                        }
                        placeholder="Write a reply..."
                        aria-label={`Reply to ${thread.title}`}
                      />
                      <button
                        type="submit"
                        className="bt-icon-btn"
                        disabled={!draft.trim()}
                        title="Send reply"
                        aria-label="Send reply"
                      >
                        <PaperPlaneTilt size={13} weight="bold" />
                      </button>
                    </form>
                  </article>
                )
              })
            )}
          </div>
        </section>

        {/* Panel 2: In Progress / Waiting */}
        <section
          className="bt-panel bt-panel--active"
          aria-label={`In Progress and Waiting, ${active.length}`}
        >
          <header className="bt-panel-head">
            <div className="bt-panel-title">
              <Clock size={14} aria-hidden="true" />
              <h2>In Progress / Waiting</h2>
            </div>
            <span className="bt-count">{active.length}</span>
          </header>
          <div className="bt-panel-body">
            {active.length === 0 ? (
              <p className="bt-empty-panel">
                No active bot threads right now.
                {closed.length > 0
                  ? ` ${closed.length} completed ${closed.length === 1 ? 'thread' : 'threads'} recorded.`
                  : ''}
              </p>
            ) : (
              active.map((thread) => {
                const stamp = formatStamp(thread.updated_at)
                const running = thread.status === 'in_progress'
                return (
                  <article key={thread.id} className="bt-card">
                    <div className="bt-card-head">
                      <span className={`bt-thread-state${running ? ' is-running' : ' is-waiting'}`}>
                        <span className="bt-dot" aria-hidden="true" />
                        {running ? 'In progress' : 'Waiting'}
                      </span>
                      <button
                        type="button"
                        className="bt-icon-btn"
                        title="Mark closed"
                        aria-label={`Close ${thread.title}`}
                        onClick={() => onCloseThread(config.id, thread.id)}
                      >
                        <Check size={12} />
                      </button>
                    </div>
                    <p className="bt-card-title pv">{thread.title}</p>
                    {thread.last_reply && (
                      <p className="bt-card-copy pv">Last reply: {thread.last_reply}</p>
                    )}
                    <div className="bt-card-meta">
                      {thread.connector && (
                        <span className="bt-chip">{connectorLabel(thread.connector)}</span>
                      )}
                      {stamp && <span className="bt-time">{stamp}</span>}
                    </div>
                  </article>
                )
              })
            )}
            {active.length > 0 && closed.length > 0 && (
              <p className="bt-panel-foot">
                {closed.length} closed {closed.length === 1 ? 'thread' : 'threads'}
              </p>
            )}
          </div>
        </section>

        {/* Panel 3: Automations & Suggestions */}
        <section
          className="bt-panel bt-panel--auto"
          aria-label="Automations and Suggestions"
        >
          <header className="bt-panel-head">
            <div className="bt-panel-title">
              <Sparkle size={14} aria-hidden="true" />
              <h2>Automations &amp; Suggestions</h2>
            </div>
            <span className="bt-count">{(bot.automations ?? []).length}</span>
          </header>
          <div className="bt-panel-body">
            {(bot.automations ?? []).length === 0 ? (
              <p className="bt-empty-panel">
                No automations attached yet. Imported schedules always start paused.
              </p>
            ) : (
              (bot.automations ?? []).map((auto) => (
                <article key={auto.id} className="bt-card">
                  <div className="bt-card-head">
                    <span className="bt-card-title pv">{auto.name}</span>
                    <Toggle
                      checked={!auto.paused}
                      onChange={() => onToggleAutomation(config.id, auto.id)}
                      label={`${auto.paused ? 'Resume' : 'Pause'} ${auto.name}`}
                      title={auto.paused ? 'Paused - click to enable' : 'Enabled - click to pause'}
                    />
                  </div>
                  <div className="bt-card-meta">
                    <span className="bt-chip bt-chip--mono">
                      {auto.schedule_or_event || auto.trigger_type}
                    </span>
                    <span className="bt-chip">{auto.paused ? 'Paused' : 'Active'}</span>
                  </div>
                  {auto.prompt && <p className="bt-card-copy pv">{auto.prompt}</p>}
                </article>
              ))
            )}

            {(bot.suggestions ?? []).length > 0 && (
              <div className="bt-suggestions">
                <h3>Suggestions</h3>
                {(bot.suggestions ?? []).map((item) => (
                  <article key={item.id} className="bt-card bt-card--suggestion">
                    <div className="bt-card-head">
                      <span className="bt-card-title">{item.title}</span>
                      <button
                        type="button"
                        className="bt-icon-btn"
                        aria-label={`Dismiss ${item.title}`}
                        title="Dismiss"
                        onClick={() => onDismissSuggestion(config.id, item.id)}
                      >
                        <X size={12} />
                      </button>
                    </div>
                    {item.detail && <p className="bt-card-copy">{item.detail}</p>}
                    <div className="bt-suggestion-actions">
                      {item.action_kind === 'connectors' ? (
                        <button
                          type="button"
                          className="bt-mini-btn"
                          onClick={() => onEdit('connectors')}
                        >
                          <Plugs size={11} aria-hidden="true" />
                          Open Connectors
                        </button>
                      ) : (
                        <button
                          type="button"
                          className="bt-mini-btn"
                          onClick={() => onPromoteSuggestion(config.id, item.id)}
                        >
                          Add paused rule
                        </button>
                      )}
                    </div>
                  </article>
                ))}
              </div>
            )}
          </div>
        </section>
      </div>

      <div className="bt-files-grid">
        <section className="bt-file-card">
          <header>
            <span className="bt-file-name">
              <FileText size={13} aria-hidden="true" />
              SOUL.md
            </span>
            <button type="button" className="bt-mini-btn" onClick={() => onEdit('soul')}>
              Edit
            </button>
          </header>
          <pre className="bt-file-preview pv">{previewSnippet(bot.soul_md)}</pre>
        </section>

        <section className="bt-file-card">
          <header>
            <span className="bt-file-name">
              <Brain size={13} aria-hidden="true" />
              MEMORY.md
              {config.memory_mode === 'harness_native' && (
                <span className="bt-chip">App native</span>
              )}
            </span>
            <div className="bt-file-actions">
              {snapshots.length > 0 && (
                <button
                  type="button"
                  className="bt-mini-btn"
                  onClick={() => onUndoMemory(config.id)}
                  title={`Restore ${snapshots[0].id}`}
                >
                  <ArrowCounterClockwise size={11} aria-hidden="true" />
                  Undo
                </button>
              )}
              <button type="button" className="bt-mini-btn" onClick={() => onEdit('memory')}>
                {snapshots.length > 0 ? `History (${snapshots.length})` : 'Edit'}
              </button>
            </div>
          </header>
          <pre className="bt-file-preview pv">
            {config.memory_mode === 'harness_native'
              ? 'Injected MEMORY.md is off while App native memory is selected.'
              : previewSnippet(bot.memory_md)}
          </pre>
        </section>
      </div>
    </div>
  )
}
