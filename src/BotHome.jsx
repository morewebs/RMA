// Bot detail surface: compact header, quiet Safety Guard disclosure, focused
// activity sections (Needs You, In Progress / Waiting, Automations &
// Suggestions), and on-demand SOUL.md / MEMORY.md previews.

import { useMemo, useState } from 'react'
import {
  ArrowCounterClockwise,
  ArrowLeft,
  Brain,
  CaretDown,
  CaretRight,
  Check,
  FileText,
  PaperPlaneTilt,
  Pause,
  PencilSimple,
  Play,
  Plugs,
  PushPin,
  PushPinSlash,
  ShieldCheck,
  TrashSimple,
  Warning,
  X,
} from '@phosphor-icons/react'
import BotFace from './BotFace.jsx'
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

function previewSnippet(text, maxLines = 8) {
  const clean = String(text ?? '').trim()
  if (!clean) return '(Empty)'
  return clean.split('\n').slice(0, maxLines).join('\n')
}

export default function BotHome({
  bot,
  pinned = false,
  harnesses = [],
  onBack = null,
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
  const [openDoc, setOpenDoc] = useState(null)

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
  const automations = bot.automations ?? []
  const suggestions = bot.suggestions ?? []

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
      {onBack && (
        <button type="button" className="bt-back-btn" onClick={onBack}>
          <ArrowLeft size={14} aria-hidden="true" />
          All bots
        </button>
      )}

      <header className="bt-home-head">
        <div className="bt-home-ident">
          <BotFace botId={config.id} avatar={config.avatar} dim={!isActive} showMark className="bt-face--home" />
          <div className="bt-home-titles">
            <div className="bt-home-title-row">
              <h1 className="pv">{config.name}</h1>
              <span className="bt-handle">@{config.handle}</span>
              <span className={`bt-state-label${isActive ? ' is-active' : ''}`}>
                <span className="bt-dot" aria-hidden="true" />
                {!config.enabled ? 'Disabled' : config.paused ? 'Paused' : 'Active'}
              </span>
            </div>
            <div className="bt-home-meta">
              <span className="bt-meta-item">
                {config.harness_id && <HarnessMark harness={config.harness_id} size={13} />}
                <span>{appName}</span>
              </span>
              <span className="bt-sep" aria-hidden="true">·</span>
              <span>{permissionModeLabel(config.permission_mode)}</span>
              {enabledConnectors.length > 0 && (
                <>
                  <span className="bt-sep" aria-hidden="true">·</span>
                  <span>{enabledConnectors.map((c) => connectorLabel(c.kind)).join(', ')}</span>
                </>
              )}
              <span className="bt-sep" aria-hidden="true">·</span>
              <button
                type="button"
                className="bt-guard-link"
                aria-expanded={guardOpen}
                onClick={() => setGuardOpen((open) => !open)}
              >
                <ShieldCheck size={12} aria-hidden="true" />
                Safety Guard
              </button>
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
            className="bt-icon-btn"
            onClick={() => onTogglePause(config.id)}
            title={config.paused ? 'Resume bot' : 'Pause bot'}
            aria-label={config.paused ? `Resume ${config.name}` : `Pause ${config.name}`}
          >
            {config.paused ? <Play size={14} /> : <Pause size={14} />}
          </button>
          <button
            type="button"
            className="bt-icon-btn"
            onClick={() => onTogglePin(config.id)}
            title={pinned ? 'Unpin bot' : 'Pin bot'}
            aria-label={pinned ? `Unpin ${config.name}` : `Pin ${config.name}`}
            aria-pressed={pinned}
          >
            {pinned ? <PushPinSlash size={14} /> : <PushPin size={14} />}
          </button>

        </div>
      </header>

      {showExposureWarning && (
        <div className="bt-alert" role="alert">
          <Warning size={15} aria-hidden="true" />
          <span>
            Full access is active with {enabledConnectors.length}{' '}
            {enabledConnectors.length === 1 ? 'external connector' : 'external connectors'}. Review
            your Access allowlist or switch to Ask for approval.
          </span>
        </div>
      )}

      {guardOpen && (
        <section className="bt-guard-drawer" aria-label="Safety Guard precedence">
          <div className="bt-guard-drawer-head">
            <strong>Safety Guard precedence</strong>
            <button
              type="button"
              className="bt-icon-btn"
              aria-label="Close Safety Guard details"
              onClick={() => setGuardOpen(false)}
            >
              <X size={12} weight="bold" />
            </button>
          </div>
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
        </section>
      )}

      {needsYou.length === 0 && active.length === 0 && (
        <section className="bt-section" aria-label="Activity">
          <div className="bt-section-head"><h2>Activity</h2></div>
          <p className="bt-quiet-line">
            {closed.length === 0
              ? 'No open threads or requests for approval.'
              : `No open threads. ${closed.length} completed.`}
          </p>
        </section>
      )}

      {needsYou.length > 0 && <section className="bt-section" aria-label={`Needs You, ${needsYou.length}`}>
        <div className="bt-section-head">
          <h2>Needs you</h2>
          {needsYou.length > 0 && <span className="bt-count is-accent">{needsYou.length}</span>}
        </div>
        <div className="bt-stack">
          {needsYou.map((thread) => {
            const replies =
              Array.isArray(thread.quick_replies) && thread.quick_replies.length > 0
                ? thread.quick_replies
                : DEFAULT_QUICK_REPLIES
            const guardMeta = thread.guard_action ? GUARD_ACTIONS[thread.guard_action] : null
            const draft = replyDrafts[thread.id] ?? ''
            const stamp = formatStamp(thread.updated_at)
            return (
              <article key={thread.id} className="bt-thread-card bt-thread-card--needs">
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
                <div className="bt-inline-meta">
                  {guardMeta && (
                    <span className={`bt-guard-badge bt-guard-badge--${guardMeta.tone}`}>
                      {guardMeta.label}
                    </span>
                  )}
                  {thread.connector && <span>{connectorLabel(thread.connector)}</span>}
                  {thread.requester && <span className="pv">by {thread.requester}</span>}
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
          })}
        </div>
      </section>}

      {active.length > 0 && <section className="bt-section" aria-label={`Open work, ${active.length}`}>
        <div className="bt-section-head">
          <h2>Open work</h2>
          {active.length > 0 && <span className="bt-count">{active.length}</span>}
        </div>
        <div className="bt-list">
          {active.map((thread) => {
            const stamp = formatStamp(thread.updated_at)
            const running = thread.status === 'in_progress'
            return (
              <div key={thread.id} className="bt-list-row">
                <div className="bt-list-copy">
                  <span className="bt-list-title-row">
                    <span className={`bt-dot${running ? ' is-active' : ''}`} aria-hidden="true" />
                    <span className="bt-list-name pv">{thread.title}</span>
                  </span>
                  <span className="bt-list-meta">
                    <span>{running ? 'In progress' : 'Waiting'}</span>
                    {thread.connector && (
                      <>
                        <span className="bt-sep" aria-hidden="true">·</span>
                        <span>{connectorLabel(thread.connector)}</span>
                      </>
                    )}
                    {stamp && (
                      <>
                        <span className="bt-sep" aria-hidden="true">·</span>
                        <span>{stamp}</span>
                      </>
                    )}
                    {thread.last_reply && (
                      <>
                        <span className="bt-sep" aria-hidden="true">·</span>
                        <span className="pv">{thread.last_reply}</span>
                      </>
                    )}
                  </span>
                </div>
                <button
                  type="button"
                  className="bt-icon-btn"
                  title="Mark closed"
                  aria-label={`Close ${thread.title}`}
                  onClick={() => onCloseThread(config.id, thread.id)}
                >
                  <Check size={13} />
                </button>
              </div>
            )
          })}
        </div>
      </section>}

      {(automations.length > 0 || suggestions.length > 0) && <section className="bt-section" aria-label="Automations and Suggestions">
        <div className="bt-section-head">
          <h2>Automations and suggestions</h2>
          {automations.length > 0 && <span className="bt-count">{automations.length}</span>}
        </div>

        <div className="bt-list">
          {automations.map((auto) => (
            <div key={auto.id} className="bt-list-row">
              <div className="bt-list-copy">
                <span className="bt-list-name pv">{auto.name}</span>
                <span className="bt-list-meta">
                  <span className="bt-mono">{auto.schedule_or_event || auto.trigger_type}</span>
                  {auto.prompt && (
                    <>
                      <span className="bt-sep" aria-hidden="true">·</span>
                      <span className="pv">{auto.prompt}</span>
                    </>
                  )}
                </span>
              </div>
              <Toggle
                checked={!auto.paused}
                onChange={() => onToggleAutomation(config.id, auto.id)}
                label={`${auto.paused ? 'Resume' : 'Pause'} ${auto.name}`}
                title={auto.paused ? 'Paused - click to enable' : 'Enabled - click to pause'}
              />
            </div>
          ))}

          {suggestions.map((item) => (
            <div key={item.id} className="bt-list-row">
              <div className="bt-list-copy">
                <span className="bt-list-name">{item.title}</span>
                {item.detail && <span className="bt-list-meta">{item.detail}</span>}
              </div>
              <div className="bt-list-trailing">
                {item.action_kind === 'connectors' ? (
                  <button
                    type="button"
                    className="bt-btn bt-btn--sm"
                    onClick={() => onEdit('connectors')}
                  >
                    <Plugs size={12} aria-hidden="true" />
                    Connectors
                  </button>
                ) : (
                  <button
                    type="button"
                    className="bt-btn bt-btn--sm"
                    onClick={() => onPromoteSuggestion(config.id, item.id)}
                  >
                    Add paused rule
                  </button>
                )}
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
            </div>
          ))}
        </div>
      </section>}


      {/* Instructions & Memory (collapsed previews on demand) */}
      <section className="bt-section" aria-label="Files">
        <div className="bt-section-head">
          <h2>Files</h2>
        </div>
        <div className="bt-list">
          <div className="bt-doc-item">
            <div className="bt-list-row">
              <button
                type="button"
                className="bt-list-main"
                aria-expanded={openDoc === 'soul'}
                onClick={() => setOpenDoc(openDoc === 'soul' ? null : 'soul')}
              >
                {openDoc === 'soul' ? (
                  <CaretDown size={12} weight="bold" aria-hidden="true" />
                ) : (
                  <CaretRight size={12} weight="bold" aria-hidden="true" />
                )}
                <FileText size={14} className="bt-doc-icon" aria-hidden="true" />
                <span className="bt-list-copy">
                  <span className="bt-list-name">Instructions</span>
                  <span className="bt-list-meta">SOUL.md</span>
                </span>
              </button>
              <button type="button" className="bt-btn bt-btn--sm" onClick={() => onEdit('soul')}>
                Edit
              </button>
            </div>
            {openDoc === 'soul' && (
              <pre className="bt-file-preview pv">{previewSnippet(bot.soul_md)}</pre>
            )}
          </div>

          <div className="bt-doc-item">
            <div className="bt-list-row">
              <button
                type="button"
                className="bt-list-main"
                aria-expanded={openDoc === 'memory'}
                onClick={() => setOpenDoc(openDoc === 'memory' ? null : 'memory')}
              >
                {openDoc === 'memory' ? (
                  <CaretDown size={12} weight="bold" aria-hidden="true" />
                ) : (
                  <CaretRight size={12} weight="bold" aria-hidden="true" />
                )}
                <Brain size={14} className="bt-doc-icon" aria-hidden="true" />
                <span className="bt-list-copy">
                  <span className="bt-list-name">Memory</span>
                  <span className="bt-list-meta">{memoryModeLabel(config.memory_mode)}</span>
                </span>
              </button>
              <div className="bt-list-trailing">
                {snapshots.length > 0 && (
                  <button
                    type="button"
                    className="bt-btn bt-btn--sm"
                    onClick={() => onUndoMemory(config.id)}
                    title={`Restore ${snapshots[0].id}`}
                  >
                    <ArrowCounterClockwise size={12} aria-hidden="true" />
                    Undo
                  </button>
                )}
                <button type="button" className="bt-btn bt-btn--sm" onClick={() => onEdit('memory')}>
                  {snapshots.length > 0 ? `History (${snapshots.length})` : 'Edit'}
                </button>
              </div>
            </div>
            {openDoc === 'memory' && (
              <pre className="bt-file-preview pv">
                {config.memory_mode === 'harness_native'
                  ? 'Injected MEMORY.md is off while App native memory is selected.'
                  : previewSnippet(bot.memory_md)}
              </pre>
            )}
          </div>
        </div>
      </section>
      <footer className="bt-home-footer">
        {armed ? (
          <button type="button" className="bt-btn bt-btn--danger bt-btn--sm" autoFocus
            onBlur={() => setArmedDelete(clearRow())}
            onKeyDown={(e) => {
              if (e.key === 'Escape') {
                e.preventDefault()
                setArmedDelete(clearRow())
              }
            }}
            onClick={() => { setArmedDelete(clearRow()); onDelete(config.id) }}>
            Confirm delete
          </button>
        ) : (
          <button type="button" className="bt-text-btn" onClick={() => setArmedDelete(armRow(armedDelete, config.id))}>
            <TrashSimple size={15} aria-hidden="true" /> Delete bot
          </button>
        )}
      </footer>
    </div>
  )
}
