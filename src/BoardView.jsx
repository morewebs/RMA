// Kanban task board view: Pending | In progress | Review | Settled.
//
// A saved task waits in Pending until its chat starts. From then on its card
// follows that chat (board.js), and opens it. Chats at work without a task
// have a card of their own.

import { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { rowPositions, settleRows } from './surface-motion.js'
import MotionFold from './MotionFold.jsx'
import {
  Archive,
  ArrowCounterClockwise,
  ArrowsLeftRight,
  CaretDown,
  Check,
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
  BOARD_STORAGE_KEY,
  boardActivity,
  buildBoardCards,
  clearChatStageOverride,
  countBoardActivity,
  decodeBoardDrag,
  encodeBoardDrag,
  filterBoardCards,
  followChats,
  groupCardsByStage,
  loadBoardState,
  moveBacklogCard,
  removeBacklogCard,
  saveBoardState,
  setChatStageOverride,
  stageLabel,
  stageMoveFromKey,
  updateBacklogCard,
} from './board.js'
import { onBoardLinked } from './board-draft.js'
import { pickable } from './harness-manager.js'
import { appTag, harnessLabel } from './harness-names.js'
import { usePhoneLayout } from './phone-layout.js'
import { folderless, projectName } from './projects.js'
import { relativeTime } from './relative-time.js'
import { armRow, clearRow, rowIsArmed } from './row-confirm.js'
import { useConsole } from './state/console.jsx'
import { loadSeen } from './unread.js'
import { PhoneAction } from './phone/PhoneHeader.jsx'
import './board.css'

const NO_TITLES = {}
const ACTIVITIES = [
  { id: null, label: 'All work' },
  { id: 'attention', label: 'Needs you', empty: 'No approvals, questions, or failed chats in this view.' },
  { id: 'running', label: 'Running', empty: 'No chats are running in this view.' },
  { id: 'unread', label: 'Unread', empty: 'No unread chats in this view.' },
]
const EMPTY_DRAFT = {
  id: null,
  title: '',
  prompt: '',
  projectId: null,
  harness: null,
}

function cardStatusLabel(card) {
  if (card.gone) return 'Chat deleted'
  if (card.archived) return card.kind === 'backlog' ? 'Chat archived' : 'Archived'
  if (!card.live) return card.chatId ? 'Starting' : 'Saved task'
  if (card.offline) return 'Offline'
  if (card.waiting) {
    if (card.attention?.kind === 'approval') return 'Needs approval'
    if (card.attention?.kind === 'question') return 'Needs an answer'
    return 'Waiting for you'
  }
  if (card.failed) return 'Failed'
  if (card.busy) return card.status === 'starting' ? 'Starting' : 'Running'
  if (card.unread) return 'Unread'
  return card.status === 'stopped' ? 'Stopped' : 'Idle'
}

function cardStatusTone(card) {
  if (card.gone) return 'muted'
  if (!card.live) return card.chatId ? 'running' : null
  return boardActivity(card) ?? (card.archived || card.offline || card.status === 'stopped' ? 'muted' : null)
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
    summariesError,
    chats,
    archived,
    projects,
    devices,
    thisDevice,
    capabilities,
  } = useConsole()
  const phone = usePhoneLayout()
  const resultsId = useId()
  const movePickerClass = `bd-stage-picker-${resultsId}`

  const [boardState, setBoardState] = useState(loadBoardState)
  const boardStateRef = useRef(boardState)
  boardStateRef.current = boardState
  const [storageWarning, setStorageWarning] = useState(false)
  const [query, setQuery] = useState('')
  const [projectFilter, setProjectFilter] = useState(null)
  const [activity, setActivity] = useState(null)
  const [picker, setPicker] = useState(null)
  const [moveMenu, setMoveMenu] = useState(null)
  const [editor, setEditor] = useState(null)
  const [expandedId, setExpandedId] = useState(null)
  const [armedDelete, setArmedDelete] = useState(null)
  const [dragging, setDragging] = useState(null)
  const [dropStage, setDropStage] = useState(null)

  const filterBtnRef = useRef(null)
  const newTaskRef = useRef(null)
  const searchRef = useRef(null)
  const activityRef = useRef(null)
  const editorOpener = useRef(null)
  const nextFocus = useRef(null)
  const formProjectRef = useRef(null)
  const formAppRef = useRef(null)
  const titleInputRef = useRef(null)
  const searchedCard = useRef(null)
  const columnsRef = useRef(null)
  const previousCards = useRef(null)
  useLayoutEffect(() => {
    settleRows(columnsRef.current, previousCards.current)
    previousCards.current = null
    if (!nextFocus.current) return
    const key = CSS.escape(nextFocus.current)
    nextFocus.current = null
    const button = columnsRef.current?.querySelector(`[data-board-card="${key}"] .bd-card-main`) ?? newTaskRef.current
    button?.focus()
  }, [boardState])
  useEffect(() => {
    if (!searchTarget?.record) return
    setQuery('')
    setProjectFilter(null)
    setActivity(null)
    setMoveMenu(null)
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
  const persist = useCallback((updater, focusKey) => {
    const current = boardStateRef.current
    const next = typeof updater === 'function' ? updater(current) : updater
    if (next === current) return
    nextFocus.current = focusKey ?? null
    previousCards.current = rowPositions(columnsRef.current, 'board')
    boardStateRef.current = next
    setBoardState(next)
    const saved = saveBoardState(next)
    setStorageWarning(!saved)
  }, [])

  // A card linked from New chat, or a board changed in another window.
  useEffect(() => {
    const read = () => {
      const next = loadBoardState()
      boardStateRef.current = next
      setBoardState(next)
    }
    const stop = onBoardLinked(read)
    const onStorage = (event) => { if (event.key === BOARD_STORAGE_KEY) read() }
    window.addEventListener('storage', onStorage)
    return () => {
      stop()
      window.removeEventListener('storage', onStorage)
    }
  }, [])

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

  // Remember what this poll settled: ended moves, each task's last stage, and
  // the chats the board has shown.
  useEffect(() => {
    if (sessionsAnswered) persist((current) => current === boardState ? followChats(current, sessions, cards) : current)
  }, [sessions, sessionsAnswered, cards, boardState, persist])

  const scoped = useMemo(
    () => filterBoardCards(cards, { projectId: projectFilter, query }),
    [cards, projectFilter, query],
  )
  const counts = useMemo(() => countBoardActivity(scoped), [scoped])
  const filtered = useMemo(() => activity ? filterBoardCards(scoped, { activity }) : scoped, [scoped, activity])
  const columns = useMemo(() => groupCardsByStage(filtered), [filtered])
  const isFiltered = Boolean(query.trim() || projectFilter || activity)
  const selectedActivity = ACTIVITIES.find((item) => item.id === activity)
  const initialError = Boolean(summariesError && !sessionsAnswered)
  const syncNotice = initialError ? 'Chats unavailable' : summariesError ? 'Refresh delayed' : ''
  const compactSyncNotice = initialError ? 'Retrying' : summariesError ? 'Stale' : ''
  const syncDetail = initialError ? 'Could not load chats. RMA will retry.'
    : summariesError ? 'Chat activity could not refresh. Showing the last available state.' : ''

  const openNewTask = (event) => {
    editorOpener.current = event.currentTarget
    setPicker(null)
    setMoveMenu(null)
    setArmedDelete(clearRow())
    setEditor({
      ...EMPTY_DRAFT,
      stage: 'pending',
      projectId: projectFilter && projectFilter !== NO_PROJECT_FILTER ? projectFilter : null,
    })
    requestAnimationFrame(() => titleInputRef.current?.focus())
  }

  const openEditTask = (card, opener) => {
    editorOpener.current = opener
    setPicker(null)
    setMoveMenu(null)
    setArmedDelete(clearRow())
    setEditor({
      id: card.id,
      title: card.title,
      prompt: card.prompt ?? '',
      projectId: card.live ? card.saved.projectId ?? null : card.projectId ?? null,
      harness: card.saved.harness ?? null,
      stage: card.stage,
    })
    requestAnimationFrame(() => titleInputRef.current?.focus())
  }

  const closeEditor = () => {
    setPicker((current) => (current?.startsWith('form-') ? null : current))
    setEditor(null)
    const opener = editorOpener.current
    if (opener?.isConnected) opener.focus({ preventScroll: true })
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
      persist((current) => updateBacklogCard(current, editor.id, payload), `backlog:${editor.id}`)
    } else {
      const current = boardStateRef.current
      const next = addBacklogCard(current, payload)
      if (next !== current) {
        // Reveal newly saved work rather than silently leaving it behind a filter.
        setActivity(null)
        setQuery('')
        if (projectFilter && projectFilter !== (next.backlog[0].projectId ?? NO_PROJECT_FILTER)) setProjectFilter(null)
        persist(next, `backlog:${next.backlog[0].id}`)
      }
    }
    closeEditor()
  }

  const moveCard = useCallback(
    (card, targetStage, focus = false) => {
      if (!card || !targetStage || card.stage === targetStage) return
      const focusKey = focus ? `${card.kind}:${card.id}` : null
      if (card.live) {
        persist((current) => setChatStageOverride(current, card.chatId, targetStage, card.derivedStage, card.sentAt), focusKey)
      } else {
        persist((current) => moveBacklogCard(current, card.id, targetStage), focusKey)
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
        tag: appTag(app.id),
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
  const menuCard = moveMenu && filtered.find(card => card.kind === moveMenu.card.kind && card.id === moveMenu.card.id)
  const renderedMenuCard = menuCard ?? moveMenu?.card
  const closeMoveMenu = useCallback(() => setMoveMenu(null), [])
  useLayoutEffect(() => {
    if (!moveMenu || (menuCard && moveMenu.opener.isConnected)) return
    // Keep the old picker mounted until this check so we can tell whether it
    // still owns focus. A live lane change remounts the card, while a change
    // to its activity can remove it from the view entirely.
    const active = document.activeElement
    if (active?.closest(`.${CSS.escape(movePickerClass)}`)) {
      const key = CSS.escape(`${moveMenu.card.kind}:${moveMenu.card.id}`)
      const replacement = columnsRef.current?.querySelector(`[data-board-card="${key}"] .bd-move-btn`)
      const activeLens = activityRef.current?.querySelector('[aria-pressed="true"]')
      const target = replacement ?? activeLens
      target?.focus()
    }
    closeMoveMenu()
  }, [moveMenu, menuCard, movePickerClass, closeMoveMenu])
  const chooseStage = (stage) => {
    closeMoveMenu()
    if (!menuCard) return
    if (stage === 'automatic') {
      persist((current) => clearChatStageOverride(current, menuCard.chatId), `${menuCard.kind}:${menuCard.id}`)
    } else {
      moveCard(menuCard, stage, true)
    }
  }

  return (
    <div className="board">
      <div className="bd-workspace">
        <PhoneAction icon={Plus} label="New task" buttonRef={newTaskRef} onClick={openNewTask} />
        <header className="bd-head">
          <h1 data-page-head="">Board</h1>
          <p className="bd-sync-status" role="status" title={syncDetail || undefined}>
            <span className="bd-sync-label" aria-hidden="true">{syncNotice}</span>
            <span className="bd-sync-label bd-sync-label--compact" aria-hidden="true">{compactSyncNotice}</span>
            <span className="bd-sr-only">{syncDetail}</span>
          </p>
          <button
            ref={phone ? undefined : newTaskRef}
            data-page-head=""
            type="button"
            className="bd-btn bd-btn--primary"
            onClick={openNewTask}
          >
            <Plus size={14} weight="bold" aria-hidden="true" />
            New task
          </button>
        </header>

        <div className="bd-toolbar">
          <label className="bd-search">
            <MagnifyingGlass size={16} aria-hidden="true" />
            <input
              ref={searchRef}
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
              placeholder="Search board"
              aria-label="Search tasks and chats"
              spellCheck={false}
            />
            {query && (
              <button
                type="button"
                className="bd-search-clear"
                onClick={() => { setQuery(''); searchRef.current?.focus() }}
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
            onClick={() => {
              setMoveMenu(null)
              setPicker((current) => (current === 'filter-project' ? null : 'filter-project'))
            }}
          >
            <FolderSimple size={14} aria-hidden="true" />
            <span className="pv">{filterProjectLabel}</span>
            <CaretDown size={11} aria-hidden="true" />
          </button>

          <button type="button" className="bd-btn bd-clear" disabled={!isFiltered} aria-label="Clear filters"
            onClick={() => {
              setQuery('')
              setProjectFilter(null)
              setActivity(null)
              searchRef.current?.focus()
            }}>
            Clear
          </button>
        </div>

        <div className="bd-activity" ref={activityRef} role="group" aria-label="Filter by chat activity">
          {ACTIVITIES.map(({ id, label }) => (
            <button key={label} type="button" className="bd-activity-filter" data-activity={id ?? 'all'}
              data-has-items={id !== null && counts[id] > 0} aria-pressed={activity === id}
              aria-controls={resultsId} onClick={() => setActivity((current) => current === id ? null : id)}>
              <span>{label}</span>
              <span className="bd-activity-count">{id === null ? scoped.length : sessionsAnswered ? counts[id] : initialError ? '–' : '…'}</span>
            </button>
          ))}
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
                    {editor.harness && <span aria-hidden="true"><HarnessMark harness={editor.harness} size={13} /></span>}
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

        <div className="bd-results" id={resultsId} ref={columnsRef} role="region" aria-label="Task board columns">
          <div className="bd-feedback" role="status">
            {storageWarning ? 'Could not save. Changes are only kept in this window.' : ''}
          </div>
          {!filtered.length && <p className="bd-empty-results" role={initialError ? undefined : 'status'}>{initialError ? 'Chats could not be loaded. RMA will retry.'
            : !sessionsAnswered ? 'Loading chats…'
            : selectedActivity?.empty ?? (isFiltered ? 'No tasks or chats match these filters.' : 'No tasks or chats yet. Add a task to get started.')}</p>}
          <div className="bd-columns" data-lens={Boolean(activity)} data-dragging={Boolean(dragging)} hidden={!filtered.length}>
            {BOARD_STAGES.map((stage) => {
              const list = columns[stage.id] ?? []
              const isDrop = dropStage === stage.id
              return (
                <section
                  key={stage.id}
                  className={`bd-col bd-col--${stage.id}${isDrop ? ' is-drop' : ''}`}
                  data-empty={!list.length}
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
                      <h2>{stage.label}</h2>
                      <span className="bd-col-count" aria-hidden="true">{list.length}</span>
                    </div>
                    {stage.id === 'pending' && (
                      <button
                        type="button"
                        className="bd-icon-btn"
                        onClick={openNewTask}
                        title="Add Pending task"
                        aria-label="Add Pending task"
                      >
                        <Plus size={13} weight="bold" />
                      </button>
                    )}
                  </header>

                  <div className="bd-col-body">
                    {list.length === 0 ? (
                      <p className="bd-empty">{isFiltered ? 'No matches' : stage.empty}</p>
                    ) : (
                      list.map((card) => {
                        const isMoveMenu = menuCard?.kind === card.kind && menuCard?.id === card.id
                        const tone = cardStatusTone(card)
                        const timeText = formatActivity(card.updatedAt)
                        // A task whose chat can be opened is a way into it.
                        const opens = Boolean(card.chatId)
                        const isExpanded = !opens && expandedId === card.id
                        const settles = card.live && card.stage === 'review' && !card.waiting
                        const armed = card.kind === 'backlog' && rowIsArmed(armedDelete, card.id)
                        const isBeingDragged = dragging?.kind === card.kind && dragging?.id === card.id

                        return (
                          <article
                            key={`${card.kind}:${card.id}`}
                            data-board-card={`${card.kind}:${card.id}`}
                            className={`bd-card${isBeingDragged ? ' is-dragging' : ''}`}
                            data-status={tone ?? undefined}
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
                              const target = stageMoveFromKey(e.key, card.stage, e)
                              if (!target) return
                              e.preventDefault()
                              moveCard(card, target, true)
                            }}
                          >
                            <div className="bd-card-top">
                              <button
                                type="button"
                                className="bd-card-main"
                                ref={card.kind === 'backlog' && card.id === searchTarget?.record ? searchedCard : undefined}
                                aria-expanded={!opens && card.prompt ? isExpanded : undefined}
                                onClick={() => {
                                  if (opens) {
                                    onOpenChat(card.chatId)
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

                                {!opens && card.prompt && (
                                  <p className={`bd-card-prompt pv${isExpanded ? ' is-expanded' : ''}`}>
                                    {card.prompt}
                                  </p>
                                )}

                                {tone && <span className="bd-status">
                                  {card.archived ? <Archive size={13} aria-hidden="true" /> :
                                    <span className="bd-status-dot" aria-hidden="true" />}
                                  {cardStatusLabel(card)}
                                </span>}
                                {(card.projectLabel && !projectFilter || mode === 'cloud' && card.device || timeText) && (
                                  <span className="bd-card-meta">
                                    {card.projectLabel && !projectFilter && (
                                      <span className="bd-meta-text pv" title={card.workspace ?? card.projectLabel}>{card.projectLabel}</span>
                                    )}
                                    {mode === 'cloud' && card.device && (
                                      <span className="bd-meta-text pv" title={card.device}>{card.device}</span>
                                    )}
                                    {timeText && <span className="bd-time">{timeText}</span>}
                                  </span>
                                )}
                              </button>
                              <button type="button" className="bd-icon-btn bd-move-btn" data-picker="board-move"
                                aria-haspopup="listbox" aria-expanded={isMoveMenu}
                                aria-label={`Move ${card.title}`}
                                title={card.overridden ? 'Move or reset stage' : 'Move to another stage (Alt+Left/Right)'}
                                onClick={(event) => {
                                  setPicker(null)
                                  setMoveMenu(isMoveMenu ? null : { card, opener: event.currentTarget })
                                }}>
                                <ArrowsLeftRight size={16} aria-hidden="true" />
                              </button>
                            </div>

                            {(card.kind === 'backlog' || settles) && (
                              <div className="bd-card-actions">
                                  {settles ? (
                                    <button
                                      type="button"
                                      className="bd-mini-btn bd-mini-btn--start"
                                      aria-label={`Settle ${card.title}`}
                                      onClick={() => moveCard(card, 'settled', true)}
                                    >
                                      <Check size={14} weight="bold" aria-hidden="true" />
                                      Settle
                                    </button>
                                  ) : (!opens || card.archived) && (
                                    <button
                                      type="button"
                                      className="bd-mini-btn bd-mini-btn--start"
                                      onClick={() => onStartTask(card)}
                                      title="Open New chat with this task's prompt and folder pre-filled"
                                    >
                                      <Play size={14} weight="fill" aria-hidden="true" />
                                      {card.gone || card.archived ? 'Start another chat' : 'Start chat'}
                                    </button>
                                  )}
                                  {card.kind === 'backlog' && <>
                                  <button
                                    type="button"
                                    className="bd-icon-btn"
                                    onClick={(event) => openEditTask(card, event.currentTarget)}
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
                                          e.currentTarget.closest('article')?.querySelector('.bd-card-main')?.focus({ preventScroll: true })
                                        }
                                      }}
                                      onClick={(event) => {
                                        setArmedDelete(clearRow())
                                        if (expandedId === card.id) setExpandedId(null)
                                        if (editor?.id === card.id) closeEditor()
                                        const row = event.currentTarget.closest('article')
                                        const neighbor = row?.nextElementSibling ?? row?.previousElementSibling
                                        const focusKey = neighbor?.dataset.boardCard ?? `backlog:${card.id}`
                                        persist((current) => removeBacklogCard(current, card.id), focusKey)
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
                                  </>}
                              </div>
                            )}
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
      </div>

      {renderedMenuCard && (
        <PickerMenu
          label="Move to stage"
          className={movePickerClass}
          items={[
            ...BOARD_STAGES.map((stage) => ({ id: stage.id, name: stage.label })),
            ...(renderedMenuCard.overridden ? [{ id: 'automatic', name: `Follow automatic stage (${stageLabel(renderedMenuCard.derivedStage)})` }] : []),
          ]}
          selectedId={renderedMenuCard.stage}
          opener={moveMenu.opener}
          hideSearch
          portal
          align="right"
          onChoose={chooseStage}
          onClose={closeMoveMenu}
        />
      )}

      {picker === 'filter-project' && (
        <PickerMenu
          label="Filter by project"
          searchPlaceholder="Filter projects..."
          items={filterItems}
          selectedId={projectFilter ?? '__all__'}
          anchor={anchorFor(filterBtnRef)}
          opener={filterBtnRef.current}
          portal
          onChoose={(id) => {
            setProjectFilter(id === '__all__' ? null : id)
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
          onChoose={(id) => {
            setEditor((current) => (current ? { ...current, projectId: id === '__none__' ? null : id } : null))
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
            item.id === '__default__' ? null : <span aria-hidden="true"><HarnessMark harness={item.id} size={14} /></span>
          }
          onChoose={(id) => {
            setEditor((current) => (current ? { ...current, harness: id === '__default__' ? null : id } : null))
            setPicker(null)
          }}
          onClose={() => setPicker(null)}
        />
      )}
    </div>
  )
}
