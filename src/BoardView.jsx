// Kanban task board view: Pending | In progress | Review | Settled.
//
// Live chats land in the column that matches their real status (running,
// waiting on approval/question, unread reply, or archived) unless moved by
// hand. Pending backlog cards hold saved prompts with an optional project and
// App so a task can wait here until the person clicks Start chat.

import { mirrorArrow } from './i18n/direction.js'
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { rowPositions, settleRows } from './surface-motion.js'
import MotionFold from './MotionFold.jsx'
import {
  Archive,
  ArrowCounterClockwise,
  ArrowLeft,
  ArrowRight,
  CaretDown,
  Cloud,
  FolderSimple,
  MagnifyingGlass,
  PencilSimple,
  Play,
  Plus,
  TrashSimple,
  X,
} from '@phosphor-icons/react'
import PickerMenu from './PickerMenu.jsx'
import { HarnessMark } from './brand-marks.jsx'
import {
  BOARD_DRAG_TYPE,
  BOARD_STAGES,
  NO_PROJECT_FILTER,
  addBacklogCard,
  adjacentStage,
  buildBoardCards,
  clearChatStageOverride,
  decodeBoardDrag,
  encodeBoardDrag,
  filterBoardCards,
  groupCardsByStage,
  loadBoardState,
  moveBacklogCard,
  pruneBoardOverrides,
  removeBacklogCard,
  saveBoardState,
  setChatStageOverride,
  stageLabel,
  stageMoveFromKey,
  updateBacklogCard,
} from './board.js'
import { pickable } from './harness-manager.js'
import { harnessLabel } from './harness-names.js'
import { usePhoneLayout } from './phone-layout.js'
import { folderless, projectName } from './projects.js'
import { relativeTime } from './relative-time.js'
import { armRow, clearRow, rowIsArmed } from './row-confirm.js'
import { useConsole } from './state/console.jsx'
import { loadSeen } from './unread.js'
import './board.css'

const NO_TITLES = {}
const EMPTY_DRAFT = {
  id: null,
  title: '',
  prompt: '',
  projectId: null,
  harness: null,
}

function cardStatusLabel(card) {
  if (card.kind === 'backlog') return 'Saved task'
  if (card.archived) return 'Archived'
  if (card.offline) return 'Offline'
  if (card.waiting) return 'Waiting'
  if (card.failed) return 'Failed'
  if (card.busy) return card.status === 'starting' ? 'Starting' : 'Running'
  if (card.unread) return 'Unread'
  return card.status === 'stopped' ? 'Stopped' : 'Idle'
}

function cardStatusTone(card) {
  if (card.kind === 'backlog') return 'pending'
  if (card.archived || card.offline) return 'muted'
  if (card.waiting || card.unread) return 'review'
  if (card.failed) return 'failed'
  if (card.busy) return 'running'
  return 'idle'
}

function formatActivity(stamp) {
  if (!stamp || !Number.isFinite(stamp) || stamp <= 0) return null
  return relativeTime(stamp)
}

export default function BoardView({
  mode = 'local',
  onOpenChat,
  onStartTask,
  searchTarget = null,
  renamedTitles = NO_TITLES,
}) {
  const {
    sessions,
    sessionsAnswered,
    chats,
    archived,
    projects,
    devices,
    thisDevice,
    capabilities,
  } = useConsole()
  const phone = usePhoneLayout()

  const [boardState, setBoardState] = useState(loadBoardState)
  const boardStateRef = useRef(boardState)
  boardStateRef.current = boardState
  const [storageWarning, setStorageWarning] = useState(false)
  const [query, setQuery] = useState('')
  const [projectFilter, setProjectFilter] = useState(null)
  const [picker, setPicker] = useState(null)
  const [editor, setEditor] = useState(null)
  const [expandedId, setExpandedId] = useState(null)
  const [armedDelete, setArmedDelete] = useState(null)
  const [dragging, setDragging] = useState(null)
  const [dropStage, setDropStage] = useState(null)

  const filterBtnRef = useRef(null)
  const formProjectRef = useRef(null)
  const formAppRef = useRef(null)
  const titleInputRef = useRef(null)
  const searchedCard = useRef(null)
  const columnsRef = useRef(null)
  const previousCards = useRef(null)
  useLayoutEffect(() => {
    settleRows(columnsRef.current, previousCards.current)
    previousCards.current = null
  }, [boardState])
  useEffect(() => {
    if (!searchTarget?.record) return
    setQuery('')
    setProjectFilter(null)
    setExpandedId(searchTarget.record)
    const frame = requestAnimationFrame(() => {
      searchedCard.current?.scrollIntoView({ block: 'nearest', inline: 'nearest' })
      searchedCard.current?.focus({ preventScroll: true })
    })
    return () => cancelAnimationFrame(frame)
  }, [searchTarget])

  // Refresh unread marks alongside session polls because Sidebar writes the
  // seen map to localStorage whenever a chat is read or marked unread.
  const seen = useMemo(() => loadSeen(), [sessions, chats])

  // Persist outside any setState updater callback so StrictMode double-invokes
  // never trigger storage writes or secondary state transitions mid-render.
  const persist = useCallback((updater) => {
    const current = boardStateRef.current
    const next = typeof updater === 'function' ? updater(current) : updater
    if (next === current) return
    previousCards.current = rowPositions(columnsRef.current, 'board')
    boardStateRef.current = next
    setBoardState(next)
    const saved = saveBoardState(next)
    setStorageWarning(!saved)
  }, [])

  // Drop stale stage overrides once the session list has answered.
  useEffect(() => {
    if (!sessionsAnswered) return
    const liveIds = new Set((sessions ?? []).map((s) => s.id))
    persist((current) => pruneBoardOverrides(current, liveIds))
  }, [sessions, sessionsAnswered, persist])

  const allHarnesses = capabilities?.harnesses ?? []
  const availableApps = useMemo(() => allHarnesses.filter(pickable), [allHarnesses])
  const liveProjects = useMemo(
    () => (projects ?? []).filter((project) => !folderless(project)),
    [projects],
  )

  const cards = useMemo(
    () =>
      buildBoardCards({
        sessions,
        chats,
        archived,
        seen,
        projects,
        devices,
        harnesses: allHarnesses,
        thisDevice,
        mode,
        state: boardState,
        renamedTitles,
      }),
    [sessions, chats, archived, seen, projects, devices, allHarnesses, thisDevice, mode, boardState, renamedTitles],
  )

  const filtered = useMemo(
    () => filterBoardCards(cards, { projectId: projectFilter, query }),
    [cards, projectFilter, query],
  )
  const columns = useMemo(() => groupCardsByStage(filtered), [filtered])
  const isFiltered = Boolean(query.trim() || projectFilter)

  const openNewTask = (defaultStage = 'pending') => {
    setPicker(null)
    setArmedDelete(clearRow())
    setEditor({
      ...EMPTY_DRAFT,
      stage: defaultStage,
      projectId: projectFilter && projectFilter !== NO_PROJECT_FILTER ? projectFilter : null,
    })
    requestAnimationFrame(() => titleInputRef.current?.focus())
  }

  const openEditTask = (card) => {
    setPicker(null)
    setArmedDelete(clearRow())
    setEditor({
      id: card.id,
      title: card.title,
      prompt: card.prompt ?? '',
      projectId: card.projectId ?? null,
      harness: card.harness ?? null,
      stage: card.stage,
    })
    requestAnimationFrame(() => titleInputRef.current?.focus())
  }

  const closeEditor = () => {
    setPicker((current) => (current?.startsWith('form-') ? null : current))
    setEditor(null)
  }

  const saveEditor = (e) => {
    e?.preventDefault()
    if (!editor) return
    if (!editor.title.trim() && !editor.prompt.trim()) return
    const project = liveProjects.find((p) => p.id === editor.projectId) ?? null
    const payload = {
      title: editor.title,
      prompt: editor.prompt,
      projectId: project?.id ?? null,
      workspace: project?.folders?.[0] ?? null,
      harness: editor.harness ?? null,
      stage: editor.stage ?? 'pending',
    }
    if (editor.id) {
      persist((current) => updateBacklogCard(current, editor.id, payload))
    } else {
      persist((current) => addBacklogCard(current, payload))
    }
    closeEditor()
  }

  const moveCard = useCallback(
    (card, targetStage) => {
      if (!card || !targetStage || card.stage === targetStage) return
      if (card.kind === 'backlog') {
        persist((current) => moveBacklogCard(current, card.id, targetStage))
      } else {
        persist((current) => setChatStageOverride(current, card.id, targetStage, card.derivedStage))
      }
    },
    [persist],
  )

  const handleDrop = (stageId, e) => {
    e.preventDefault()
    const payload = decodeBoardDrag(e.dataTransfer?.getData(BOARD_DRAG_TYPE)) ?? dragging
    setDropStage(null)
    setDragging(null)
    if (!payload) return
    const target = cards.find((card) => card.kind === payload.kind && card.id === payload.id)
    if (target) moveCard(target, stageId)
  }

  const filterProjectLabel =
    projectFilter === NO_PROJECT_FILTER
      ? 'No project'
      : projectFilter
        ? projectName((projects ?? []).find((p) => p.id === projectFilter))
        : 'All projects'

  const filterItems = useMemo(
    () => [
      { id: '__all__', name: 'All projects' },
      ...liveProjects.map((project) => ({
        id: project.id,
        name: projectName(project),
        detail: project.folders?.[0] ?? '',
      })),
      { id: NO_PROJECT_FILTER, name: 'No project' },
    ],
    [liveProjects],
  )

  const formProjectItems = useMemo(
    () => [
      { id: '__none__', name: 'No project' },
      ...liveProjects.map((project) => ({
        id: project.id,
        name: projectName(project),
        detail: project.folders?.[0] ?? '',
      })),
    ],
    [liveProjects],
  )

  const formAppItems = useMemo(
    () => [
      { id: '__default__', name: 'Default App' },
      ...availableApps.map((app) => ({
        id: app.id,
        name: harnessLabel(app, allHarnesses),
      })),
    ],
    [availableApps, allHarnesses],
  )

  const anchorFor = (ref) => {
    const rect = ref.current?.getBoundingClientRect()
    return rect ? { left: rect.left, top: rect.bottom + 4 } : null
  }

  const editorProjectName = editor?.projectId
    ? projectName(liveProjects.find((p) => p.id === editor.projectId))
    : 'No project'
  const editorAppName = editor?.harness ? harnessLabel(editor.harness, allHarnesses) : 'Default App'

  return (
    <div className="board">
      <div className="bd-workspace">
        <header className="bd-head">
          <div className="bd-head-copy">
            <h1>Board</h1>
            <span className="bd-total">
              {isFiltered && cards.length !== filtered.length ? `${filtered.length} of ${cards.length}` : filtered.length} items
            </span>
          </div>
          <button
            type="button"
            className="bd-btn bd-btn--primary"
            onClick={() => openNewTask('pending')}
          >
            <Plus size={14} weight="bold" aria-hidden="true" />
            New task
          </button>
        </header>

        {storageWarning && (
          <p className="bd-warning" role="status">
            Could not save board changes to local storage. Edits remain only for this window session.
          </p>
        )}

        <div className="bd-toolbar">
          <label className="bd-search">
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
              placeholder="Search tasks and chats"
              aria-label="Search tasks and chats"
              spellCheck={false}
            />
            {query && (
              <button
                type="button"
                className="bd-search-clear"
                onClick={() => setQuery('')}
                aria-label="Clear search"
                title="Clear search"
              >
                <X size={14} weight="bold" aria-hidden="true" />
              </button>
            )}
          </label>

          <button
            ref={filterBtnRef}
            type="button"
            className={`bd-btn bd-picker-btn${projectFilter ? ' is-active' : ''}`}
            data-picker="board-project-filter"
            aria-haspopup="listbox"
            aria-expanded={picker === 'filter-project'}
            onClick={() => setPicker((current) => (current === 'filter-project' ? null : 'filter-project'))}
          >
            <FolderSimple size={14} aria-hidden="true" />
            <span className="pv">{filterProjectLabel}</span>
            <CaretDown size={11} aria-hidden="true" />
          </button>

          {isFiltered && (
            <button
              type="button"
              className="bd-btn"
              onClick={() => {
                setQuery('')
                setProjectFilter(null)
              }}
            >
              Clear
            </button>
          )}
        </div>

        <MotionFold open={!!editor}>{editor && (
          <form
            className="bd-editor"
            onSubmit={saveEditor}
            onKeyDown={(e) => {
              if (e.key === 'Escape' && !picker) {
                e.preventDefault()
                closeEditor()
              }
            }}
          >
            <div className="bd-editor-head">
              <h2>{editor.id ? 'Edit task' : 'New task'}</h2>
              <button
                type="button"
                className="bd-icon-btn"
                onClick={closeEditor}
                aria-label="Close task form"
                title="Close"
              >
                <X size={14} weight="bold" />
              </button>
            </div>
            <div className="bd-editor-fields">
              <label className="bd-field">
                <span>Title</span>
                <input
                  ref={titleInputRef}
                  type="text"
                  value={editor.title}
                  onChange={(e) => setEditor((current) => ({ ...current, title: e.target.value }))}
                  placeholder="Short task title (or derive from prompt)"
                />
              </label>
              <label className="bd-field">
                <span>Saved prompt</span>
                <textarea
                  rows={3}
                  value={editor.prompt}
                  onChange={(e) => setEditor((current) => ({ ...current, prompt: e.target.value }))}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
                      e.preventDefault()
                      saveEditor()
                    }
                  }}
                  placeholder="Prompt to pre-fill when you start a chat from this card..."
                />
              </label>
              <div className="bd-editor-pickers">
                <div className="bd-field">
                  <span>Project</span>
                  <button
                    ref={formProjectRef}
                    type="button"
                    className="bd-btn bd-picker-btn"
                    data-picker="board-form-project"
                    aria-haspopup="listbox"
                    aria-expanded={picker === 'form-project'}
                    onClick={() =>
                      setPicker((current) => (current === 'form-project' ? null : 'form-project'))
                    }
                  >
                    <FolderSimple size={14} aria-hidden="true" />
                    <span className="pv">{editorProjectName}</span>
                    <CaretDown size={11} aria-hidden="true" />
                  </button>
                </div>
                <div className="bd-field">
                  <span>App</span>
                  <button
                    ref={formAppRef}
                    type="button"
                    className="bd-btn bd-picker-btn"
                    data-picker="board-form-app"
                    aria-haspopup="listbox"
                    aria-expanded={picker === 'form-app'}
                    onClick={() => setPicker((current) => (current === 'form-app' ? null : 'form-app'))}
                  >
                    {editor.harness && <HarnessMark harness={editor.harness} size={13} />}
                    <span>{editorAppName}</span>
                    <CaretDown size={11} aria-hidden="true" />
                  </button>
                </div>
              </div>
            </div>
            <div className="bd-editor-foot">
              <div className="bd-editor-actions">
                <button type="button" className="bd-btn" onClick={closeEditor}>
                  Cancel
                </button>
                <button
                  type="submit"
                  className="bd-btn bd-btn--primary"
                  disabled={!editor.title.trim() && !editor.prompt.trim()}
                >
                  {editor.id ? 'Save task' : 'Add task'}
                </button>
              </div>
            </div>
          </form>
        )}</MotionFold>

        <div className="bd-columns" ref={columnsRef} role="region" aria-label="Task board columns">
          {BOARD_STAGES.map((stage) => {
            const list = columns[stage.id] ?? []
            const isDrop = dropStage === stage.id
            return (
              <section
                key={stage.id}
                className={`bd-col bd-col--${stage.id}${isDrop ? ' is-drop' : ''}`}
                aria-label={`${stage.label}, ${list.length} ${list.length === 1 ? 'item' : 'items'}`}
                onDragOver={(e) => {
                  if (!e.dataTransfer?.types?.includes(BOARD_DRAG_TYPE)) return
                  e.preventDefault()
                  e.dataTransfer.dropEffect = 'move'
                  if (dropStage !== stage.id) setDropStage(stage.id)
                }}
                onDragLeave={(e) => {
                  if (dropStage === stage.id && !e.currentTarget.contains(e.relatedTarget)) {
                    setDropStage(null)
                  }
                }}
                onDrop={(e) => handleDrop(stage.id, e)}
              >
                <header className="bd-col-head">
                  <div className="bd-col-title">
                    <span className={`bd-stage-dot bd-stage-dot--${stage.id}`} aria-hidden="true" />
                    <h2>{stage.label}</h2>
                    <span className="bd-col-count">{list.length}</span>
                  </div>
                  {stage.id === 'pending' && (
                    <button
                      type="button"
                      className="bd-icon-btn"
                      onClick={() => openNewTask('pending')}
                      title="Add Pending task"
                      aria-label="Add Pending task"
                    >
                      <Plus size={13} weight="bold" />
                    </button>
                  )}
                </header>

                <div className="bd-col-body">
                  {list.length === 0 ? (
                    <p className="bd-empty">{isFiltered ? 'No matching items.' : stage.empty}</p>
                  ) : (
                    list.map((card) => {
                      const prevStage = adjacentStage(card.stage, -1)
                      const nextStage = adjacentStage(card.stage, 1)
                      const tone = cardStatusTone(card)
                      const timeText = formatActivity(card.updatedAt)
                      const isExpanded = card.kind === 'backlog' && expandedId === card.id
                      const armed = card.kind === 'backlog' && rowIsArmed(armedDelete, card.id)
                      const isBeingDragged = dragging?.kind === card.kind && dragging?.id === card.id

                      return (
                        <article
                          key={`${card.kind}:${card.id}`}
                          data-board-card={`${card.kind}:${card.id}`}
                          className={`bd-card bd-card--${card.kind}${isBeingDragged ? ' is-dragging' : ''}${
                            card.unread ? ' is-unread' : ''
                          }`}
                          draggable={!phone}
                          onDragStart={(e) => {
                            e.dataTransfer.setData(BOARD_DRAG_TYPE, encodeBoardDrag(card.kind, card.id))
                            e.dataTransfer.effectAllowed = 'move'
                            setDragging({ kind: card.kind, id: card.id })
                          }}
                          onDragEnd={() => {
                            setDragging(null)
                            setDropStage(null)
                          }}
                          onKeyDown={(e) => {
                            if (e.target.closest('input, textarea')) return
                            const target = stageMoveFromKey(mirrorArrow(e.key), card.stage, e)
                            if (!target) return
                            e.preventDefault()
                            moveCard(card, target)
                          }}
                        >
                          <button
                            type="button"
                            className="bd-card-main"
                            ref={card.kind === 'backlog' && card.id === searchTarget?.record ? searchedCard : undefined}
                            aria-expanded={card.kind === 'backlog' ? isExpanded : undefined}
                            onClick={() => {
                              if (card.kind === 'chat') {
                                onOpenChat(card.id)
                              } else {
                                setExpandedId((current) => (current === card.id ? null : card.id))
                              }
                            }}
                          >
                            <div className="bd-card-title-row">
                              {card.harness && (
                                <span className="bd-card-mark" title={card.appLabel ?? undefined}>
                                  <HarnessMark harness={card.harness} size={14} />
                                </span>
                              )}
                              <span className="bd-card-title pv">{card.title}</span>
                              {mode === 'local' && card.synced && (
                                <Cloud size={11} className="bd-synced" aria-label="Syncs to your devices" />
                              )}
                            </div>

                            {card.kind === 'backlog' && card.prompt && (
                              <p className={`bd-card-prompt pv${isExpanded ? ' is-expanded' : ''}`}>
                                {card.prompt}
                              </p>
                            )}

                            <div className="bd-card-meta">
                              {(card.waiting || card.failed || card.busy || card.unread || card.archived || card.offline) && (
                                <span className={`bd-status bd-status--${tone}`}>
                                  {card.archived ? (
                                    <Archive size={11} aria-hidden="true" />
                                  ) : (
                                    <span className="bd-status-dot" aria-hidden="true" />
                                  )}
                                  {cardStatusLabel(card)}
                                </span>
                              )}
                              {card.projectLabel && (
                                <span className="bd-meta-text pv" title={card.workspace ?? card.projectLabel}>
                                  {card.projectLabel}
                                </span>
                              )}
                              {mode === 'cloud' && card.device && (
                                <span className="bd-meta-text pv">{card.device}</span>
                              )}
                              {timeText && <span className="bd-time">{timeText}</span>}
                            </div>
                          </button>

                          <div className={`bd-card-foot${armed ? ' is-pinned' : ''}`}>
                            <div className="bd-move-group">
                              <button
                                type="button"
                                className="bd-icon-btn"
                                disabled={!prevStage}
                                title={prevStage ? `Move to ${stageLabel(prevStage)} (Alt+Left)` : 'At first stage'}
                                aria-label={
                                  prevStage ? `Move ${card.title} to ${stageLabel(prevStage)}` : 'At first stage'
                                }
                                onClick={() => moveCard(card, prevStage)}
                              >
                                <ArrowLeft className="rtl-flip" size={12} weight="bold" />
                              </button>
                              <button
                                type="button"
                                className="bd-icon-btn"
                                disabled={!nextStage}
                                title={nextStage ? `Move to ${stageLabel(nextStage)} (Alt+Right)` : 'At last stage'}
                                aria-label={
                                  nextStage ? `Move ${card.title} to ${stageLabel(nextStage)}` : 'At last stage'
                                }
                                onClick={() => moveCard(card, nextStage)}
                              >
                                <ArrowRight className="rtl-flip" size={12} weight="bold" />
                              </button>
                              {card.overridden && (
                                <button
                                  type="button"
                                  className="bd-icon-btn bd-reset-btn"
                                  title={`Follow automatic stage (${stageLabel(card.derivedStage)})`}
                                  aria-label={`Reset ${card.title} to automatic stage ${stageLabel(card.derivedStage)}`}
                                  onClick={() => persist((current) => clearChatStageOverride(current, card.id))}
                                >
                                  <ArrowCounterClockwise size={12} />
                                </button>
                              )}
                            </div>

                            {card.kind === 'backlog' && (
                              <div className="bd-card-actions">
                                <button
                                  type="button"
                                  className="bd-mini-btn bd-mini-btn--start"
                                  onClick={() => onStartTask(card)}
                                  title="Open New chat with this task's prompt and folder pre-filled"
                                >
                                  <Play size={14} weight="fill" aria-hidden="true" />
                                  Start chat
                                </button>
                                <button
                                  type="button"
                                  className="bd-icon-btn"
                                  onClick={() => openEditTask(card)}
                                  title="Edit task"
                                  aria-label={`Edit ${card.title}`}
                                >
                                  <PencilSimple size={12} />
                                </button>
                                {armed ? (
                                  <button
                                    type="button"
                                    className="bd-mini-btn bd-mini-btn--danger"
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
                                      if (expandedId === card.id) setExpandedId(null)
                                      if (editor?.id === card.id) setEditor(null)
                                      persist((current) => removeBacklogCard(current, card.id))
                                    }}
                                  >
                                    Delete?
                                  </button>
                                ) : (
                                  <button
                                    type="button"
                                    className="bd-icon-btn bd-icon-btn--danger"
                                    onClick={() => setArmedDelete((current) => armRow(current, card.id))}
                                    title="Delete task"
                                    aria-label={`Delete ${card.title}`}
                                  >
                                    <TrashSimple size={12} />
                                  </button>
                                )}
                              </div>
                            )}
                          </div>
                        </article>
                      )
                    })
                  )}
                </div>
              </section>
            )
          })}
        </div>
      </div>

      {picker === 'filter-project' && (
        <PickerMenu
          label="Filter by project"
          searchPlaceholder="Filter projects..."
          items={filterItems}
          selectedId={projectFilter ?? '__all__'}
          anchor={anchorFor(filterBtnRef)}
          opener={filterBtnRef.current}
          portal
          onChoose={(item) => {
            setProjectFilter(item.id === '__all__' ? null : item.id)
            setPicker(null)
          }}
          onClose={() => setPicker(null)}
        />
      )}

      {picker === 'form-project' && editor && (
        <PickerMenu
          label="Choose project"
          searchPlaceholder="Filter projects..."
          items={formProjectItems}
          selectedId={editor.projectId ?? '__none__'}
          anchor={anchorFor(formProjectRef)}
          opener={formProjectRef.current}
          portal
          onChoose={(item) => {
            setEditor((current) => (current ? { ...current, projectId: item.id === '__none__' ? null : item.id } : null))
            setPicker(null)
          }}
          onClose={() => setPicker(null)}
        />
      )}

      {picker === 'form-app' && editor && (
        <PickerMenu
          label="Choose App"
          searchPlaceholder="Filter Apps..."
          items={formAppItems}
          selectedId={editor.harness ?? '__default__'}
          anchor={anchorFor(formAppRef)}
          opener={formAppRef.current}
          portal
          renderIcon={(item) =>
            item.id === '__default__' ? null : <HarnessMark harness={item.id} size={14} />
          }
          onChoose={(item) => {
            setEditor((current) => (current ? { ...current, harness: item.id === '__default__' ? null : item.id } : null))
            setPicker(null)
          }}
          onClose={() => setPicker(null)}
        />
      )}
    </div>
  )
}
