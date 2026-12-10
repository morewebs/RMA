// GitHub & Linear Issues / PR CI Checks panel: clean underline tabs, title-first
// divided rows, quiet inline metadata, and 1-click chat handoff actions.

import { PanelSkeleton } from './web/ConsoleSkeleton.jsx'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import {
  ArrowSquareOut,
  ArrowsClockwise,
  CaretDown,
  CaretRight,
  ChatCircleText,
  CheckCircle,
  Clock,
  MagnifyingGlass,
  PaperPlaneTilt,
  Tag,
  Terminal,
  WarningCircle,
  X,
  XCircle,
} from '@phosphor-icons/react'
import PickerMenu from './PickerMenu.jsx'
import { errorCopy } from './error-copy.js'
import {
  ISSUE_SOURCES,
  ISSUE_STATES,
  ISSUE_TABS,
  collectLabels,
  createGithubClient,
  filterIssues,
  formatFailingCheckPrompt,
  formatIssueChatPrompt,
  formatReviewCommentsPrompt,
  normalizeIssue,
  normalizePr,
  safeExternalUrl,
  summarizeChecks,
} from './issues.js'
import { useConsole } from './state/console.jsx'
import './overhaul-panels.css'

async function deliverPrompt(prompt, handler, meta) {
  if (typeof handler === 'function') {
    await handler(prompt, meta)
    return 'sent'
  }
  if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
    await navigator.clipboard.writeText(prompt)
    return 'copied'
  }
  return 'ready'
}

export default function IssuesView({
  repo = null,
  initialIssues = null,
  initialPrs = null,
  onStartChatFromIssue = null,
  onSendToChat = null,
}) {
  const consoleState = useConsole()
  const api = consoleState?.api ?? null
  const client = useMemo(() => createGithubClient({ api }), [api])

  const [tab, setTab] = useState('issues')
  const [stateFilter, setStateFilter] = useState('open')
  const [labelFilter, setLabelFilter] = useState('all')
  const [sourceFilter, setSourceFilter] = useState('all')
  const [query, setQuery] = useState('')
  const [labelMenuOpen, setLabelMenuOpen] = useState(false)
  const labelBtnRef = useRef(null)

  const [issues, setIssues] = useState(() =>
    Array.isArray(initialIssues) ? initialIssues.map(normalizeIssue).filter(Boolean) : [],
  )
  const [prs, setPrs] = useState(() =>
    Array.isArray(initialPrs) ? initialPrs.map(normalizePr).filter(Boolean) : [],
  )
  const [status, setStatus] = useState(initialIssues || initialPrs ? 'ready' : 'idle')
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState(null)
  const [feedback, setFeedback] = useState(null)
  const [expandedPrId, setExpandedPrId] = useState(null)
  const [prLoadingId, setPrLoadingId] = useState(null)

  const refresh = useCallback(async () => {
    setLoading(true)
    setError(null)
    try {
      const [issueRes, prRes] = await Promise.all([
        client.listIssues({ repo, state: 'all' }),
        client.listPrs({ repo, state: 'all' }),
      ])
      if (issueRes.status === 'ready') setIssues(issueRes.items)
      if (prRes.status === 'ready') setPrs(prRes.items)
      if (issueRes.status === 'gh-missing' || prRes.status === 'gh-missing') {
        setStatus('gh-missing')
      } else if (issueRes.status === 'unmounted' && prRes.status === 'unmounted') {
        setStatus('unmounted')
      } else {
        setStatus('ready')
      }
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setLoading(false)
    }
  }, [client, repo])

  useEffect(() => {
    if (initialIssues || initialPrs) return
    refresh()
  }, [initialIssues, initialPrs, refresh])

  const activeItems = tab === 'issues' ? issues : prs
  const allLabels = useMemo(() => collectLabels(activeItems), [activeItems])
  const hasLinear = useMemo(() => issues.some((item) => item.source === 'linear'), [issues])

  const labelPickerItems = useMemo(
    () => [
      { id: 'all', name: 'All labels' },
      ...allLabels.map((lbl) => ({ id: lbl, name: lbl })),
    ],
    [allLabels],
  )

  const visible = useMemo(
    () =>
      filterIssues(activeItems, {
        state: stateFilter,
        label: labelFilter,
        source: tab === 'issues' ? sourceFilter : 'all',
        query,
      }),
    [activeItems, stateFilter, labelFilter, sourceFilter, query, tab],
  )

  const handleTogglePr = useCallback(
    async (pr) => {
      if (expandedPrId === pr.id) {
        setExpandedPrId(null)
        return
      }
      setExpandedPrId(pr.id)
      if (!pr.number || (pr.checks.length > 0 && pr.comments.length > 0)) return
      setPrLoadingId(pr.id)
      setError(null)
      try {
        const [checksRes, commentsRes] = await Promise.all([
          client.getPrChecks(pr.number, { repo }),
          client.getPrComments(pr.number, { repo }),
        ])
        if (checksRes.status === 'ready' || commentsRes.status === 'ready') {
          setPrs((prev) =>
            prev.map((item) => {
              if (item.id !== pr.id) return item
              const nextChecks = checksRes.status === 'ready' ? checksRes.checks : item.checks
              const nextComments =
                commentsRes.status === 'ready' ? commentsRes.comments : item.comments
              return {
                ...item,
                checks: nextChecks,
                comments: nextComments,
                checksSummary: summarizeChecks(nextChecks),
              }
            }),
          )
        }
      } catch (err) {
        setError(errorCopy(err))
      } finally {
        setPrLoadingId(null)
      }
    },
    [client, expandedPrId, repo],
  )

  const handleStartFromIssue = useCallback(
    async (issue) => {
      setError(null)
      try {
        const prompt = formatIssueChatPrompt(issue)
        const outcome = await deliverPrompt(
          prompt,
          onStartChatFromIssue
            ? (text) => onStartChatFromIssue({ prompt: text, issue })
            : onSendToChat,
          { kind: 'issue', issue },
        )
        setFeedback(
          outcome === 'sent'
            ? `Started draft from ${issue.key}.`
            : `Copied prompt for ${issue.key}.`,
        )
      } catch (err) {
        setError(errorCopy(err))
      }
    },
    [onSendToChat, onStartChatFromIssue],
  )

  const handleSendPrContext = useCallback(
    async (pr, kind) => {
      setError(null)
      try {
        const prompt =
          kind === 'comments'
            ? pr.comments.length > 0
              ? formatReviewCommentsPrompt(pr)
              : await client.getPrFixPrompt(pr, { repo, kind: 'comments' })
            : pr.checks.some((c) => c.status === 'failing')
              ? formatFailingCheckPrompt(pr)
              : await client.getPrFixPrompt(pr, { repo, kind: 'checks' })
        const outcome = await deliverPrompt(prompt, onSendToChat, { kind, pr })
        const subject = kind === 'comments' ? 'review comments' : 'failing check details'
        setFeedback(
          outcome === 'sent'
            ? `Sent ${subject} from ${pr.key} to chat.`
            : `Copied ${subject} from ${pr.key}.`,
        )
      } catch (err) {
        setError(errorCopy(err))
      }
    },
    [client, onSendToChat, repo],
  )

  const hasFilters =
    stateFilter !== 'open' || labelFilter !== 'all' || sourceFilter !== 'all' || Boolean(query.trim())

  return (
    <div className="op-page">
      <div className="op-wrap">
        <header className="op-head">
          <h1>Issues &amp; pull requests</h1>
          <button
            type="button"
            className="op-btn op-btn--sm"
            onClick={refresh}
            disabled={loading}
          >
            <ArrowsClockwise size={13} aria-hidden="true" />
            {loading ? 'Refreshing...' : 'Refresh'}
          </button>
        </header>

        <div className="op-tabs" role="group" aria-label="Tracker sections">
          {ISSUE_TABS.map((entry) => {
            const count = entry.id === 'issues' ? issues.length : prs.length
            const active = tab === entry.id
            return (
              <button
                key={entry.id}
                type="button"
                aria-pressed={active}
                className={`op-tab${active ? ' is-on' : ''}`}
                onClick={() => {
                  setTab(entry.id)
                  setLabelFilter('all')
                  setLabelMenuOpen(false)
                }}
              >
                <span>{entry.label}</span>
                {count > 0 && <span className="op-tab-count">{count}</span>}
              </button>
            )
          })}
        </div>

        {status === 'gh-missing' && (
          <div className="op-notice" role="status">
            <Terminal size={14} aria-hidden="true" />
            <span>
              Install GitHub CLI (<code>gh</code>) and run <code>gh auth login</code>, then click
              Refresh.
            </span>
          </div>
        )}

        {feedback && (
          <div className="op-notice op-notice--ok" role="status">
            <span>{feedback}</span>
            <button
              type="button"
              className="op-icon-btn"
              onClick={() => setFeedback(null)}
              aria-label="Dismiss notice"
            >
              <X size={14} weight="bold" aria-hidden="true" />
            </button>
          </div>
        )}

        {error && (
          <p className="op-error" role="alert">
            {error}
          </p>
        )}

        {activeItems.length > 0 && (
          <div className="op-toolbar">
            <label className="op-search">
              <MagnifyingGlass size={16} aria-hidden="true" />
              <input
                type="text"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Escape') {
                    e.preventDefault()
                    if (query) setQuery('')
                    else e.currentTarget.blur()
                  }
                }}
                placeholder={tab === 'issues' ? 'Search issues...' : 'Search pull requests...'}
                aria-label={tab === 'issues' ? 'Search issues' : 'Search pull requests'}
                spellCheck={false}
              />
              {query && (
                <button
                  type="button"
                  className="op-search-clear"
                  onClick={() => setQuery('')}
                  aria-label="Clear search"
                >
                  <X size={14} weight="bold" aria-hidden="true" />
                </button>
              )}
            </label>

            <div className="op-pills" role="group" aria-label="Filter by state">
              {ISSUE_STATES.map((entry) => (
                <button
                  key={entry.id}
                  type="button"
                  className={`op-pill${stateFilter === entry.id ? ' is-on' : ''}`}
                  aria-pressed={stateFilter === entry.id}
                  onClick={() => setStateFilter(entry.id)}
                >
                  {entry.label}
                </button>
              ))}
            </div>

            {tab === 'issues' && hasLinear && (
              <div className="op-pills" role="group" aria-label="Filter by source">
                {ISSUE_SOURCES.map((entry) => (
                  <button
                    key={entry.id}
                    type="button"
                    className={`op-pill${sourceFilter === entry.id ? ' is-on' : ''}`}
                    aria-pressed={sourceFilter === entry.id}
                    onClick={() => setSourceFilter(entry.id)}
                  >
                    {entry.label}
                  </button>
                ))}
              </div>
            )}

            {allLabels.length > 0 && (
              <div className="op-picker-anchor">
                <button
                  ref={labelBtnRef}
                  type="button"
                  className={`op-btn op-btn--sm${labelFilter !== 'all' ? ' is-on' : ''}`}
                  aria-haspopup="listbox"
                  aria-expanded={labelMenuOpen}
                  data-picker="issue-label"
                  onClick={() => setLabelMenuOpen((open) => !open)}
                >
                  <Tag size={16} aria-hidden="true" />
                  <span>{labelFilter === 'all' ? 'Label' : labelFilter}</span>
                  <CaretDown size={11} aria-hidden="true" />
                </button>
                {labelMenuOpen && (
                  <PickerMenu
                    label="label"
                    searchPlaceholder="Filter labels..."
                    items={labelPickerItems}
                    selectedId={labelFilter}
                    opener={labelBtnRef.current}
                    onChoose={(id) => {
                      setLabelFilter(id)
                      setLabelMenuOpen(false)
                    }}
                    onClose={() => setLabelMenuOpen(false)}
                  />
                )}
              </div>
            )}
          </div>
        )}

        {globalThis.window?.__OPENREMOTE_WEB__ && status === 'idle' && !error && !activeItems.length ? (
          <PanelSkeleton label={tab === 'issues' ? 'Loading issues' : 'Loading pull requests'} />
        ) : visible.length === 0 ? (
          <section className="op-empty-box">
            <p>
              {activeItems.length === 0
                ? status === 'gh-missing'
                  ? 'Sign in with gh auth login to view issues and pull requests.'
                  : tab === 'issues'
                    ? 'No issues found for this repository.'
                    : 'No pull requests found for this repository.'
                : 'No items match the current filters.'}
            </p>
            {activeItems.length > 0 && hasFilters ? (
              <button
                type="button"
                className="op-btn op-btn--sm"
                onClick={() => {
                  setQuery('')
                  setStateFilter('all')
                  setLabelFilter('all')
                  setSourceFilter('all')
                }}
              >
                Clear filters
              </button>
            ) : (
              <button type="button" className="op-btn op-btn--sm" onClick={refresh} disabled={loading}>
                Refresh
              </button>
            )}
          </section>
        ) : tab === 'issues' ? (
          <ul className="op-list" aria-label="Issues">
            {visible.map((issue) => {
              const issueHref = safeExternalUrl(issue.url)
              return (
                <li key={issue.id} className="op-list-item">
                  <div className="op-row-main">
                    <span
                      className={`op-state-dot${issue.state === 'open' ? ' is-open' : ' is-closed'}`}
                      aria-hidden="true"
                    />
                    <div className="op-row-copy">
                      <span className="op-row-title pv">{issue.title}</span>
                      <div className="op-meta-row">
                        <span className="op-mono">{issue.key}</span>
                        {issue.source === 'linear' && (
                          <span className="op-tone-accent">Linear</span>
                        )}
                        {issue.labels.slice(0, 3).map((lbl) => (
                          <span key={lbl} className="op-chip pv">
                            {lbl}
                          </span>
                        ))}
                        {issue.author && <span className="pv">by {issue.author}</span>}
                      </div>
                    </div>

                    <div className="op-row-trailing">
                      {issueHref && (
                        <a
                          className="op-icon-btn"
                          href={issueHref}
                          target="_blank"
                          rel="noreferrer"
                          aria-label={`Open ${issue.key} in browser`}
                          title="Open in browser"
                        >
                          <ArrowSquareOut size={14} />
                        </a>
                      )}
                      <button
                        type="button"
                        className="op-btn op-btn--sm"
                        title="Start chat from issue"
                        aria-label={`Start chat from issue ${issue.key}`}
                        onClick={() => handleStartFromIssue(issue)}
                      >
                        <PaperPlaneTilt size={16} aria-hidden="true" />
                        Start chat
                      </button>
                    </div>
                  </div>
                </li>
              )
            })}
          </ul>
        ) : (
          <ul className="op-list" aria-label="Pull Requests">
            {visible.map((pr) => {
              const expanded = expandedPrId === pr.id
              const failingCount = pr.checksSummary.failing
              const passingCount = pr.checksSummary.passing
              return (
                <li key={pr.id} className="op-list-item">
                  <div className="op-row-main">
                    <button
                      type="button"
                      className="op-disclosure"
                      aria-expanded={expanded}
                      onClick={() => handleTogglePr(pr)}
                    >
                      {expanded ? (
                        <CaretDown size={12} weight="bold" aria-hidden="true" />
                      ) : (
                        <CaretRight size={12} weight="bold" aria-hidden="true" />
                      )}
                      <span
                        className={`op-state-dot${pr.state === 'open' ? ' is-open' : ' is-closed'}`}
                        aria-hidden="true"
                      />
                      <span className="op-row-copy">
                        <span className="op-row-title pv">{pr.title}</span>
                        <span className="op-meta-row">
                          <span className="op-mono">{pr.key}</span>
                          {pr.draft && <span>Draft</span>}
                          {pr.branch && (
                            <span className="op-mono pv">
                              {pr.branch}
                              {pr.baseBranch ? ` -> ${pr.baseBranch}` : ''}
                            </span>
                          )}
                          {failingCount > 0 && (
                            <span className="op-tone-danger">{failingCount} failing</span>
                          )}
                          {failingCount === 0 && passingCount > 0 && (
                            <span className="op-tone-ok">{passingCount} passing</span>
                          )}
                        </span>
                      </span>
                    </button>

                    <div className="op-row-trailing">
                      <button
                        type="button"
                        className={`op-btn op-btn--sm${failingCount > 0 ? ' op-btn--danger' : ''}`}
                        title="Send failing check to chat"
                        aria-label={`Send failing check to chat for ${pr.key}`}
                        onClick={() => handleSendPrContext(pr, 'checks')}
                      >
                        <WarningCircle size={13} aria-hidden="true" />
                        Fix checks
                      </button>
                      <button
                        type="button"
                        className="op-btn op-btn--sm"
                        title="Send review comments to chat"
                        aria-label={`Send review comments to chat for ${pr.key}`}
                        onClick={() => handleSendPrContext(pr, 'comments')}
                      >
                        <ChatCircleText size={13} aria-hidden="true" />
                        Comments
                      </button>
                    </div>
                  </div>

                  {expanded && (
                    <div className="op-row-detail">
                      {prLoadingId === pr.id ? (
                        <p className="op-hint">Loading checks and review comments...</p>
                      ) : (
                        <div className="op-pr-grid">
                          <section className="op-subpanel">
                            <h3>CI Checks ({pr.checks.length})</h3>
                            {pr.checks.length === 0 ? (
                              <p className="op-hint">No CI checks reported.</p>
                            ) : (
                              <ul className="op-sublist">
                                {pr.checks.map((check) => (
                                  <li key={check.id} className="op-check-row">
                                    {check.status === 'passing' ? (
                                      <CheckCircle
                                        size={13}
                                        className="op-tone-ok"
                                        aria-hidden="true"
                                      />
                                    ) : check.status === 'failing' ? (
                                      <XCircle
                                        size={13}
                                        className="op-tone-danger"
                                        aria-hidden="true"
                                      />
                                    ) : (
                                      <Clock
                                        size={13}
                                        className="op-tone-muted"
                                        aria-hidden="true"
                                      />
                                    )}
                                    <span className="op-check-name pv">{check.name}</span>
                                    <span className="op-hint op-mono">{check.conclusion}</span>
                                  </li>
                                ))}
                              </ul>
                            )}
                          </section>

                          <section className="op-subpanel">
                            <h3>Review Comments ({pr.comments.length})</h3>
                            {pr.comments.length === 0 ? (
                              <p className="op-hint">No inline review comments.</p>
                            ) : (
                              <ul className="op-sublist">
                                {pr.comments.map((comment) => (
                                  <li key={comment.id} className="op-comment-row">
                                    <div className="op-meta-row">
                                      <span className="op-mono pv">
                                        {comment.path
                                          ? `${comment.path}${comment.line ? `:L${comment.line}` : ''}`
                                          : 'General'}
                                      </span>
                                      <span className="pv">@{comment.author}</span>
                                    </div>
                                    <p className="op-comment-body pv">{comment.body}</p>
                                  </li>
                                ))}
                              </ul>
                            )}
                          </section>
                        </div>
                      )}
                    </div>
                  )}
                </li>
              )
            })}
          </ul>
        )}
      </div>
    </div>
  )
}
