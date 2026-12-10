// Daily Shipping Feed view: clean chronological stream (`Today`, `Yesterday`,
// ISO dates) aggregating shipped chats with commits/PRs, completed automation
// runs, and settled board tasks, filterable by project, App, kind, and search.

import { useCallback, useMemo, useRef, useState } from 'react'
import {
  ArrowSquareOut,
  CaretDown,
  ChatText,
  CheckCircle,
  ClockCounterClockwise,
  FolderSimple,
  GitCommit,
  GitDiff,
  MagnifyingGlass,
  SlidersHorizontal,
  X,
} from '@phosphor-icons/react'
import PickerMenu from './PickerMenu.jsx'
import { HarnessMark } from './brand-marks.jsx'
import { harnessLabel } from './harness-names.js'
import { errorCopy } from './error-copy.js'
import {
  FEED_KINDS,
  buildShippingFeed,
  collectFeedApps,
  collectFeedProjects,
  filterFeedItems,
  formatFeedClock,
  groupFeedByDay,
  loadFeedFilterPrefs,
  normalizeFeedItem,
  safeExternalUrl,
  saveFeedFilterPrefs,
} from './feed.js'
import './teleport-feed.css'

export default function FeedView({
  items = null,
  chats = [],
  automations = [],
  boardTasks = [],
  onOpenChat = null,
  onOpenDiff = null,
  now = null,
}) {
  const initialPrefs = useMemo(loadFeedFilterPrefs, [])
  const [kind, setKind] = useState(initialPrefs.kind)
  const [projectId, setProjectId] = useState(initialPrefs.projectId)
  const [appId, setAppId] = useState(initialPrefs.appId)
  const prefsRef = useRef(initialPrefs)
  prefsRef.current = { kind, projectId, appId }

  const [query, setQuery] = useState('')
  const [openPicker, setOpenPicker] = useState(null)
  const [error, setError] = useState(null)
  const [storageWarning, setStorageWarning] = useState(false)
  const projectBtnRef = useRef(null)
  const appBtnRef = useRef(null)

  const commitPrefs = useCallback((patch) => {
    const next = { ...prefsRef.current, ...patch }
    prefsRef.current = next
    setKind(next.kind)
    setProjectId(next.projectId)
    setAppId(next.appId)
    const saved = saveFeedFilterPrefs(next)
    setStorageWarning(!saved)
  }, [])

  const allItems = useMemo(() => {
    if (Array.isArray(items)) {
      return items.map(normalizeFeedItem).filter(Boolean)
    }
    return buildShippingFeed({ chats, automations, boardTasks })
  }, [items, chats, automations, boardTasks])

  const projects = useMemo(() => collectFeedProjects(allItems), [allItems])
  const apps = useMemo(() => collectFeedApps(allItems), [allItems])

  const activeProjectId =
    projectId === 'all' || projects.some((p) => p.id === projectId) ? projectId : 'all'
  const activeAppId = appId === 'all' || apps.some((a) => a.id === appId) ? appId : 'all'

  const projectPickerItems = useMemo(
    () => [
      { id: 'all', name: 'All projects' },
      ...projects.map((p) => ({ id: p.id, name: p.name, veiled: true })),
    ],
    [projects],
  )

  const appPickerItems = useMemo(
    () => [
      { id: 'all', name: 'All Apps' },
      ...apps.map((a) => ({ id: a.id, name: harnessLabel(a.id) || a.name })),
    ],
    [apps],
  )

  const filtered = useMemo(
    () =>
      filterFeedItems(allItems, {
        kind,
        projectId: activeProjectId,
        appId: activeAppId,
        query,
      }),
    [allItems, kind, activeProjectId, activeAppId, query],
  )

  const groups = useMemo(
    () => groupFeedByDay(filtered, { now: now ?? Date.now() }),
    [filtered, now],
  )

  const handleJump = useCallback(async (fn, item) => {
    if (typeof fn !== 'function') return
    setError(null)
    try {
      await fn(item)
    } catch (err) {
      setError(errorCopy(err))
    }
  }, [])

  const selectedProjectName =
    activeProjectId === 'all'
      ? 'All projects'
      : projects.find((p) => p.id === activeProjectId)?.name ?? 'Project'
  const selectedAppName =
    activeAppId === 'all' ? 'All Apps' : harnessLabel(activeAppId) || activeAppId

  const hasFilters = kind !== 'all' || activeProjectId !== 'all' || activeAppId !== 'all' || Boolean(query.trim())

  return (
    <div className="tf-page">
      <div className="tf-wrap">
        <header className="tf-head">
          <div className="tf-head-title">
            <h1>Activity feed</h1>
            {allItems.length > 0 && (
              <span className="tf-stat">
                {filtered.length}
                {filtered.length !== allItems.length ? ` / ${allItems.length}` : ''}
              </span>
            )}
          </div>
          <div className="tf-pills" role="group" aria-label="Filter by activity type">
            {FEED_KINDS.map((entry) => (
              <button
                key={entry.id}
                type="button"
                className={`tf-pill${kind === entry.id ? ' is-on' : ''}`}
                aria-pressed={kind === entry.id}
                onClick={() => commitPrefs({ kind: entry.id })}
              >
                {entry.label}
              </button>
            ))}
          </div>
        </header>

        {storageWarning && (
          <p className="tf-notice" role="status">
            Could not save feed filters to local storage.
          </p>
        )}
        {error && (
          <p className="tf-error" role="alert">
            {error}
          </p>
        )}

        {allItems.length > 0 && (
          <div className="tf-toolbar">
            <label className="tf-search">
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
                placeholder="Search shipped work..."
                aria-label="Search shipped work"
                spellCheck={false}
              />
              {query && (
                <button
                  type="button"
                  className="tf-search-clear"
                  onClick={() => setQuery('')}
                  aria-label="Clear feed search"
                >
                  <X size={14} weight="bold" aria-hidden="true" />
                </button>
              )}
            </label>

            {projects.length > 0 && (
              <div className="tf-picker-anchor">
                <button
                  ref={projectBtnRef}
                  type="button"
                  className={`tf-btn tf-btn--sm${activeProjectId !== 'all' ? ' is-on' : ''}`}
                  aria-haspopup="listbox"
                  aria-expanded={openPicker === 'project'}
                  data-picker="feed-project"
                  onClick={() => setOpenPicker(openPicker === 'project' ? null : 'project')}
                >
                  <FolderSimple size={16} aria-hidden="true" />
                  <span className={activeProjectId !== 'all' ? 'pv' : undefined}>
                    {selectedProjectName}
                  </span>
                  <CaretDown size={11} aria-hidden="true" />
                </button>
                {openPicker === 'project' && (
                  <PickerMenu
                    label="project"
                    searchPlaceholder="Filter projects..."
                    items={projectPickerItems}
                    selectedId={activeProjectId}
                    opener={projectBtnRef.current}
                    onChoose={(id) => {
                      commitPrefs({ projectId: id })
                      setOpenPicker(null)
                    }}
                    onClose={() => setOpenPicker(null)}
                  />
                )}
              </div>
            )}

            {apps.length > 0 && (
              <div className="tf-picker-anchor">
                <button
                  ref={appBtnRef}
                  type="button"
                  className={`tf-btn tf-btn--sm${activeAppId !== 'all' ? ' is-on' : ''}`}
                  aria-haspopup="listbox"
                  aria-expanded={openPicker === 'app'}
                  data-picker="feed-app"
                  onClick={() => setOpenPicker(openPicker === 'app' ? null : 'app')}
                >
                  <SlidersHorizontal size={16} aria-hidden="true" />
                  <span>{selectedAppName}</span>
                  <CaretDown size={11} aria-hidden="true" />
                </button>
                {openPicker === 'app' && (
                  <PickerMenu
                    label="App"
                    searchPlaceholder="Filter Apps..."
                    items={appPickerItems}
                    selectedId={activeAppId}
                    opener={appBtnRef.current}
                    renderIcon={(item) =>
                      item.id !== 'all' ? <HarnessMark harness={item.id} size={13} /> : null
                    }
                    onChoose={(id) => {
                      commitPrefs({ appId: id })
                      setOpenPicker(null)
                    }}
                    onClose={() => setOpenPicker(null)}
                  />
                )}
              </div>
            )}
          </div>
        )}

        {groups.length === 0 ? (
          <section className="tf-empty">
            <p>
              {allItems.length === 0
                ? 'Nothing shipped yet. Completed chats with commits or PRs, finished automations, and settled tasks show up here.'
                : 'No shipped items match the active filters.'}
            </p>
            {hasFilters && (
              <button
                type="button"
                className="tf-btn tf-btn--sm"
                onClick={() => {
                  setQuery('')
                  commitPrefs({ kind: 'all', projectId: 'all', appId: 'all' })
                }}
              >
                Clear filters
              </button>
            )}
          </section>
        ) : (
          <div className="tf-days">
            {groups.map((group) => (
              <section key={group.dateKey} className="tf-day" aria-label={group.label}>
                <header className="tf-day-head">
                  <h2>{group.label}</h2>
                  <span className="tf-stat">{group.items.length}</span>
                </header>

                <ul className="tf-feed-list">
                  {group.items.map((item) => {
                    const prHref = safeExternalUrl(item.prUrl)
                    const canOpenChat = Boolean(item.chatId && typeof onOpenChat === 'function')
                    const canOpenDiff = Boolean(
                      item.diffAvailable && typeof onOpenDiff === 'function',
                    )
                    return (
                      <li key={item.id} className="tf-feed-item">
                        <span className={`tf-kind-icon is-kind-${item.kind}`} aria-hidden="true">
                          {item.kind === 'automation' ? (
                            <ClockCounterClockwise size={14} />
                          ) : item.kind === 'task' ? (
                            <CheckCircle size={14} />
                          ) : (
                            <ChatText size={14} />
                          )}
                        </span>

                        <div className="tf-feed-main">
                          <div className="tf-feed-title pv">{item.title}</div>
                          {item.summary && <p className="tf-feed-summary pv">{item.summary}</p>}
                          <div className="tf-meta-row">
                            <span className="tf-time tf-mono">
                              {formatFeedClock(item.completedAt)}
                            </span>
                            {item.appId && (
                              <span className="tf-meta-inline">
                                <HarnessMark harness={item.appId} size={12} />
                                {harnessLabel(item.appId) || item.appName || item.appId}
                              </span>
                            )}
                            {item.projectName && (
                              <span className="tf-meta-inline pv">{item.projectName}</span>
                            )}
                            {item.commits.slice(0, 2).map((commit, idx) => (
                              <span
                                key={`${commit.sha}-${idx}`}
                                className="tf-meta-inline tf-mono pv"
                                title={commit.message || commit.sha}
                              >
                                <GitCommit size={11} aria-hidden="true" />
                                {commit.sha || 'commit'}
                              </span>
                            ))}
                            {item.commits.length > 2 && (
                              <span className="tf-hint">+{item.commits.length - 2} commits</span>
                            )}
                          </div>
                        </div>

                        <div className="tf-feed-actions">
                          {prHref && (
                            <a
                              className="tf-btn tf-btn--sm"
                              href={prHref}
                              target="_blank"
                              rel="noreferrer"
                            >
                              <ArrowSquareOut size={16} aria-hidden="true" />
                              {item.prLabel || 'PR'}
                            </a>
                          )}
                          {canOpenDiff && (
                            <button
                              type="button"
                              className="tf-btn tf-btn--sm"
                              onClick={() => handleJump(onOpenDiff, item)}
                            >
                              <GitDiff size={16} aria-hidden="true" />
                              Diff
                            </button>
                          )}
                          {canOpenChat && (
                            <button
                              type="button"
                              className="tf-btn tf-btn--sm"
                              onClick={() => handleJump(onOpenChat, item)}
                            >
                              Open
                            </button>
                          )}
                        </div>
                      </li>
                    )
                  })}
                </ul>
              </section>
            ))}
          </div>
        )}
      </div>
    </div>
  )
}
