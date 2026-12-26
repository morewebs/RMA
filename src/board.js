// Kanban task board rules: Pending | In progress | Review | Settled.
//
// One card is one piece of work. A saved task starts in Pending; the chat
// started from it is linked to it, and from then on the card stands where its
// chat does: In progress while the App works, Review when it stops, until the
// person settles it or sends more. A chat without a card is on the board while
// it works or waits to be read, and stays once the board has shown it. Cards,
// links and moves by hand live in localStorage on this computer under one
// versioned key with safe JSON repair. Pure helpers only; every rule runs
// without a DOM.

import { deviceName, sessionsForMode } from './cloud.js'
import { attentionForSession } from './needs-you.js'
import { harnessLabel } from './harness-names.js'
import { projectIndex, projectName, projectWorkspace } from './projects.js'
import { shownTitle } from './rename-chat.js'
import { chatLabel } from './bot-names.js'
import { botOf } from './bot-chats.js'
import { chatStatus, titleFrom, workspaceName } from './state/reducer.js'
import { canonical, isBusy, isWaiting } from './status-words.js'
import { isUnread } from './unread.js'

export const BOARD_STORAGE_KEY = 'openremote-task-board'
export const BOARD_DRAG_TYPE = 'application/x-openremote-board-card'
export const NO_PROJECT_FILTER = '__none__'

export const BOARD_STAGES = [
  {
    id: 'pending',
    label: 'Pending',
    empty: 'No pending tasks.',
  },
  {
    id: 'in_progress',
    label: 'In progress',
    empty: 'Nothing in progress.',
  },
  {
    id: 'review',
    label: 'Review',
    empty: 'Nothing waiting for review.',
  },
  {
    id: 'settled',
    label: 'Settled',
    empty: 'No settled tasks.',
  },
]

export const STAGE_IDS = BOARD_STAGES.map((stage) => stage.id)
const STAGE_SET = new Set(STAGE_IDS)

function defaultStorage() {
  try {
    return globalThis.localStorage ?? null
  } catch {
    return null
  }
}

function cleanOptionalString(value) {
  if (typeof value !== 'string') return null
  const trimmed = value.trim()
  return trimmed.length > 0 ? trimmed : null
}

function cleanStamp(value, fallback) {
  return typeof value === 'number' && Number.isFinite(value) && value >= 0 ? value : fallback
}

function makeTaskId(now, count) {
  return `task-${now}-${count}-${Math.random().toString(36).slice(2, 7)}`
}

/** Whether `stage` is one of the four board columns. */
export function isValidStage(stage) {
  return typeof stage === 'string' && STAGE_SET.has(stage)
}

/** Display label for a stage id. */
export function stageLabel(stage) {
  return BOARD_STAGES.find((entry) => entry.id === stage)?.label ?? 'Pending'
}

/** Neighboring stage id (`delta` = -1 for left, +1 for right), or null at edges. */
export function adjacentStage(stage, delta) {
  const index = STAGE_IDS.indexOf(stage)
  if (index < 0 || !delta) return null
  const next = index + (delta < 0 ? -1 : 1)
  return next >= 0 && next < STAGE_IDS.length ? STAGE_IDS[next] : null
}

/**
 * Keyboard shortcut mapping on a focused card: Alt+ArrowLeft / `[` moves left,
 * Alt+ArrowRight / `]` moves right. Returns the destination stage id or null.
 */
export function stageMoveFromKey(key, stage, { altKey = false, ctrlKey = false, metaKey = false } = {}) {
  if (ctrlKey || metaKey) return null
  if (altKey && key === 'ArrowLeft') return adjacentStage(stage, -1)
  if (altKey && key === 'ArrowRight') return adjacentStage(stage, 1)
  if (!altKey && key === '[') return adjacentStage(stage, -1)
  if (!altKey && key === ']') return adjacentStage(stage, 1)
  return null
}

/** Empty board persistence state. */
export function emptyBoardState() {
  return { version: 1, overrides: {}, moves: {}, shown: [], backlog: [] }
}

// How many chats the board remembers having shown.
const SHOWN_CAP = 300
// How long a chat just started may be missing from the list before the card
// says it is gone.
const LINK_GRACE = 60_000

function normalizeBacklogCard(raw, fallbackNow = 0) {
  if (!raw || typeof raw !== 'object') return null
  const id = cleanOptionalString(raw.id)
  if (!id) return null
  const prompt = typeof raw.prompt === 'string' ? raw.prompt.trim() : ''
  const rawTitle = typeof raw.title === 'string' ? raw.title.trim() : ''
  const title = rawTitle || (prompt ? titleFrom(prompt) : '')
  if (!title) return null
  const stage = isValidStage(raw.stage) ? raw.stage : 'pending'
  const createdAt = cleanStamp(raw.createdAt, fallbackNow)
  const updatedAt = cleanStamp(raw.updatedAt, createdAt)
  const chatId = cleanOptionalString(raw.chatId)
  const pastChats = Array.isArray(raw.pastChats) ? raw.pastChats.filter((chat) => cleanOptionalString(chat)) : []
  return {
    id,
    title,
    prompt,
    stage,
    workspace: cleanOptionalString(raw.workspace),
    projectId: cleanOptionalString(raw.projectId),
    harness: cleanOptionalString(raw.harness),
    createdAt,
    updatedAt,
    // The chat doing this work, the machine it runs on and the chats before it.
    ...(chatId ? { chatId, chatMachine: cleanOptionalString(raw.chatMachine), linkedAt: cleanStamp(raw.linkedAt, 0) } : {}),
    ...(pastChats.length ? { pastChats } : {}),
  }
}

/** Repair parsed JSON into a safe board state object. */
export function normalizeBoardState(raw) {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return emptyBoardState()
  const overrides = {}
  if (raw.overrides && typeof raw.overrides === 'object' && !Array.isArray(raw.overrides)) {
    for (const [chatId, stage] of Object.entries(raw.overrides)) {
      if (chatId && isValidStage(stage)) overrides[chatId] = stage
    }
  }
  // When the person had last sent to a chat they moved by hand.
  const moves = {}
  for (const id of Object.keys(overrides)) {
    const stamp = cleanStamp(raw.moves?.[id], null)
    if (stamp != null) moves[id] = stamp
  }
  const shown = Array.isArray(raw.shown)
    ? [...new Set(raw.shown.filter((id) => cleanOptionalString(id)))].slice(-SHOWN_CAP) : []
  const seenIds = new Set()
  const backlog = []
  if (Array.isArray(raw.backlog)) {
    for (const entry of raw.backlog) {
      const clean = normalizeBacklogCard(entry)
      if (!clean || seenIds.has(clean.id)) continue
      seenIds.add(clean.id)
      backlog.push(clean)
    }
  }
  return { version: 1, overrides, moves, shown, backlog }
}

/** Read board overrides and backlog cards from localStorage with safe JSON fallback. */
export function loadBoardState(storage = defaultStorage()) {
  if (!storage) return emptyBoardState()
  try {
    const raw = storage.getItem(BOARD_STORAGE_KEY)
    if (!raw) return emptyBoardState()
    return normalizeBoardState(JSON.parse(raw))
  } catch {
    return emptyBoardState()
  }
}

/** Write normalized board state to localStorage. Returns whether the write succeeded. */
export function saveBoardState(state, storage = defaultStorage()) {
  if (!storage) return false
  try {
    storage.setItem(BOARD_STORAGE_KEY, JSON.stringify(normalizeBoardState(state)))
    return true
  } catch {
    return false
  }
}

/**
 * Derive a chat's Kanban stage from its real state:
 * - archived -> `settled`
 * - pending decision or waiting status (while online) -> `review`
 * - starting / working (`running`), or waiting with nothing to answer -> `in_progress`
 * - failed turn, or a reply nobody has read -> `review`
 * - at rest -> `review` when it is on the board (`onBoard`: its task is, or
 *   the board has shown it), else null: a chat nobody put here is not work
 */
export function deriveChatStage(row, { archived = false, unread = false, waiting, onBoard = false } = {}) {
  if (archived || row?.archived === true) return 'settled'
  const status = canonical(row?.liveStatus ?? row?.polledStatus ?? row?.status)
  if (!row?.offline && (waiting ?? (row?.pendingDecision === true || isWaiting(status)))) return 'review'
  // Waiting with nothing to answer is a turn that goes on: the answer was just
  // given, or the question does not hold the App up.
  if (isBusy(status) || (!row?.offline && isWaiting(status))) return 'in_progress'
  if (status === 'failed') return 'review'
  if (unread || onBoard) return 'review'
  return null
}

/** The stage the person moved a chat to, which holds until they send to it again. */
export function heldStage(state, chatId, sentAt = 0) {
  const stage = state?.overrides?.[chatId]
  if (!isValidStage(stage)) return null
  const moved = state.moves?.[chatId]
  return moved != null && sentAt > moved ? null : stage
}

/**
 * Set or clear a chat's explicit stage override. Moving a chat back to its
 * derived stage deletes the override so future status changes flow naturally.
 */
export function setChatStageOverride(state, chatId, stage, derivedStage = null, sentAt = 0) {
  const base = state ?? emptyBoardState()
  if (!chatId) return base
  if (stage === null || stage === undefined || (derivedStage && stage === derivedStage)) {
    return clearChatStageOverride(base, chatId)
  }
  if (!isValidStage(stage)) return base
  if (base.overrides?.[chatId] === stage && base.moves?.[chatId] === sentAt) return base
  return {
    ...base,
    overrides: { ...base.overrides, [chatId]: stage },
    moves: { ...base.moves, [chatId]: sentAt },
  }
}

/** Remove an explicit stage override for `chatId`. */
export function clearChatStageOverride(state, chatId) {
  const base = state ?? emptyBoardState()
  if (!chatId || !Object.prototype.hasOwnProperty.call(base.overrides ?? {}, chatId)) return base
  const overrides = { ...base.overrides }
  delete overrides[chatId]
  const moves = { ...base.moves }
  delete moves[chatId]
  return { ...base, overrides, moves }
}

/**
 * What the board learns from a poll: a move by hand ends when the person sends
 * more, a linked card keeps the last stage of its chat, and a chat the board
 * shows stays on it. An empty list is no proof that every chat is gone.
 * Returns the same state when nothing is new.
 */
export function followChats(state, sessions, cards) {
  const base = state ?? emptyBoardState()
  if (!sessions?.length) return base
  const byId = new Map(sessions.map((session) => [session.id, session]))
  const overrides = {}
  const moves = {}
  for (const [id, stage] of Object.entries(base.overrides ?? {})) {
    if (!byId.has(id)) continue
    const sentAt = byId.get(id).last_prompt_at ?? 0
    if (!heldStage(base, id, sentAt)) continue
    overrides[id] = stage
    moves[id] = base.moves?.[id] ?? sentAt
  }
  const shown = new Set((base.shown ?? []).filter((id) => byId.has(id)))
  const stages = new Map()
  for (const card of cards ?? []) {
    if (card.kind === 'backlog') stages.set(card.id, card)
    else if (!card.archived && !byId.get(card.id)?.parent) shown.add(card.id)
  }
  const backlog = (base.backlog ?? []).map((item) => {
    const card = stages.get(item.id)
    if (!card?.live) return item
    const chatMachine = byId.get(item.chatId)?.executor ?? null
    return card.stage === item.stage && chatMachine === (item.chatMachine ?? null) ? item
      : { ...item, stage: card.stage, chatMachine }
  })
  const next = { ...base, overrides, moves, shown: [...shown].slice(-SHOWN_CAP), backlog }
  const same = JSON.stringify([next.overrides, next.moves, next.shown, next.backlog])
    === JSON.stringify([base.overrides ?? {}, base.moves ?? {}, base.shown ?? [], base.backlog ?? []])
  return same ? base : next
}

/** Create a new backlog card (defaults to `pending`). Blank title + prompt is ignored. */
export function addBacklogCard(state, input, { now = Date.now(), id = null } = {}) {
  const base = state ?? emptyBoardState()
  if (!input || typeof input !== 'object') return base
  const card = normalizeBacklogCard(
    {
      ...input,
      id: id ?? makeTaskId(now, (base.backlog?.length ?? 0) + 1),
      stage: isValidStage(input.stage) ? input.stage : 'pending',
      createdAt: now,
      updatedAt: now,
    },
    now,
  )
  if (!card) return base
  return {
    ...base,
    backlog: [card, ...(base.backlog ?? [])],
  }
}

/** Edit an existing backlog card by id. Leaves state unchanged when id is missing or title+prompt clear out. */
export function updateBacklogCard(state, cardId, patch, { now = Date.now() } = {}) {
  const base = state ?? emptyBoardState()
  if (!cardId || !patch || typeof patch !== 'object') return base
  const list = base.backlog ?? []
  const index = list.findIndex((card) => card.id === cardId)
  if (index < 0) return base
  const existing = list[index]
  const next = normalizeBacklogCard(
    {
      ...existing,
      ...patch,
      id: existing.id,
      createdAt: existing.createdAt,
      updatedAt: now,
    },
    now,
  )
  if (!next) return base
  const backlog = list.slice()
  backlog[index] = next
  return { ...base, backlog }
}

/**
 * The chat started from a card is its work from now on. The one before it
 * stays with the card, so it does not come back as a card of its own.
 */
export function linkBacklogChat(state, cardId, chatId, { now = Date.now() } = {}) {
  const card = (state?.backlog ?? []).find((entry) => entry.id === cardId)
  if (!card || !chatId || card.chatId === chatId) return state ?? emptyBoardState()
  return updateBacklogCard(state, cardId, {
    chatId, chatMachine: null, linkedAt: now, stage: 'in_progress',
    pastChats: card.chatId ? [...(card.pastChats ?? []), card.chatId] : card.pastChats,
  }, { now })
}

/** Move a backlog card to another board stage. */
export function moveBacklogCard(state, cardId, stage, { now = Date.now() } = {}) {
  if (!isValidStage(stage)) return state ?? emptyBoardState()
  const existing = (state?.backlog ?? []).find((card) => card.id === cardId)
  if (!existing || existing.stage === stage) return state ?? emptyBoardState()
  return updateBacklogCard(state, cardId, { stage }, { now })
}

/** Delete a backlog card by id. */
export function removeBacklogCard(state, cardId) {
  const base = state ?? emptyBoardState()
  const list = base.backlog ?? []
  const backlog = list.filter((card) => card.id !== cardId)
  return backlog.length === list.length ? base : { ...base, backlog }
}

/** Serialize/parse a private drag payload so board cards cannot be confused with text selections. */
export function encodeBoardDrag(kind, id) {
  return JSON.stringify({ kind, id })
}

export function decodeBoardDrag(raw) {
  if (typeof raw !== 'string' || !raw) return null
  try {
    const parsed = JSON.parse(raw)
    if ((parsed?.kind === 'chat' || parsed?.kind === 'backlog') && typeof parsed.id === 'string' && parsed.id) {
      return { kind: parsed.kind, id: parsed.id }
    }
    return null
  } catch {
    return null
  }
}

/**
 * Build the cards: one per saved task, standing where its chat does, and one
 * per chat that is on the board without a task.
 */
export function buildBoardCards({
  sessions = [],
  chats = {},
  archived = new Set(),
  seen = {},
  projects = [],
  devices = [],
  harnesses = [],
  thisDevice = null,
  mode = 'local',
  state = emptyBoardState(),
  renamedTitles = {},
  now = Date.now(),
} = {}) {
  const folders = projectIndex(projects)
  const projectsById = new Map((projects ?? []).map((project) => [project.id, project]))
  const archivedSet = archived instanceof Set ? archived : new Set(archived ?? [])
  const backlog = state?.backlog ?? []
  const linked = new Set(backlog.map((item) => item.chatId).filter(Boolean))
  const past = new Set(backlog.flatMap((item) => item.pastChats ?? []))
  const shown = new Set(state?.shown ?? [])
  const cards = []

  const chatFacts = (session) => {
    const isArchived = archivedSet.has(session.id)
    const elsewhere = Boolean(session.executor && session.executor !== thisDevice)
    const device = elsewhere ? (devices ?? []).find((d) => d.id === session.executor) : null
    const offline = Boolean(elsewhere && !device?.online)
    const record = chats?.[session.id] ?? null
    const liveStatus = record?.status ?? null
    const polledStatus = chatStatus(session.status)
    const status = liveStatus ?? (offline ? 'idle' : polledStatus ?? 'idle')
    const updatedAt = Math.max(session.updated_at ?? 0, record?.updatedAt ?? 0)
    const unread = !isArchived && isUnread(seen, { id: session.id, liveStatus, polledStatus, status, updatedAt })
    const attention = !isArchived && !offline ? attentionForSession(session, record) : null
    const waiting = Boolean(attention)
    const sentAt = session.last_prompt_at ?? 0
    const override = heldStage(state, session.id, sentAt)
    const derivedStage = deriveChatStage(
      { liveStatus, polledStatus, status, offline },
      { archived: isArchived, unread, waiting, onBoard: linked.has(session.id) || shown.has(session.id) || Boolean(override) },
    )
    const current = liveStatus ?? polledStatus ?? status
    const workspace = record?.workspace ?? session.workspace ?? null
    return {
      live: true,
      chatId: session.id,
      sentAt,
      stage: override ?? derivedStage,
      derivedStage,
      overridden: Boolean(override),
      status,
      busy: !isArchived && !offline && !waiting && isBusy(current),
      waiting,
      attention,
      failed: !isArchived && !offline && canonical(current) === 'failed',
      unread,
      archived: isArchived,
      offline,
      synced: Boolean(session.executor),
      device: elsewhere ? deviceName(devices, session.executor) : null,
      harness: session.harness ?? null,
      appLabel: session.harness ? harnessLabel(session.harness, harnesses) : null,
      workspace,
      project: workspace ? folders.get(projectWorkspace({ workspace })) ?? null : null,
      bot: Boolean(botOf(session)),
      updatedAt,
      title: shownTitle(renamedTitles?.[session.id], chatLabel(session, record)),
    }
  }
  // A bot's own folder is not one a person picked, so its name says nothing.
  const add = ({ project, bot = false, ...card }) => cards.push({
    ...card,
    projectId: project?.id ?? null,
    projectLabel: project ? projectName(project) : card.workspace && !bot ? workspaceName(card.workspace) : null,
  })

  const here = new Map()
  for (const session of sessionsForMode(sessions, mode, thisDevice)) {
    here.set(session.id, session)
    if (linked.has(session.id)) continue
    const facts = chatFacts(session)
    // A task's earlier chat is part of its card, unless it is at work again.
    if (past.has(session.id) && !facts.busy && !facts.waiting) continue
    if (facts.stage) add({ kind: 'chat', id: session.id, prompt: '', ...facts })
  }

  const everywhere = new Set((sessions ?? []).map((session) => session.id))
  for (const item of backlog) {
    const project =
      (item.projectId ? projectsById.get(item.projectId) ?? null : null) ??
      (item.workspace ? folders.get(projectWorkspace({ workspace: item.workspace })) ?? null : null)
    const own = {
      kind: 'backlog',
      id: item.id,
      title: item.title,
      prompt: item.prompt,
      createdAt: item.createdAt,
      // What the task was saved with, for its form and for another chat.
      saved: { projectId: item.projectId, workspace: item.workspace, harness: item.harness },
    }
    const session = item.chatId ? here.get(item.chatId) : null
    if (session) {
      const facts = chatFacts(session)
      add({ ...facts, ...own, project: facts.project ?? project })
      continue
    }
    // The chat belongs to the other of Local and Cloud, and so does its card.
    const away = item.chatId && (everywhere.has(item.chatId) || (item.chatMachine && item.chatMachine !== thisDevice && mode === 'local'))
    if (away) continue
    const starting = Boolean(item.chatId && (chats?.[item.chatId] || now - (item.linkedAt ?? 0) < LINK_GRACE))
    const gone = Boolean(item.chatId && !starting)
    add({
      ...own,
      live: false,
      gone,
      ...(starting ? { chatId: item.chatId } : {}),
      stage: gone && item.stage === 'in_progress' ? 'review' : item.stage,
      derivedStage: 'pending',
      overridden: false,
      status: 'pending',
      busy: false,
      waiting: false,
      failed: false,
      unread: false,
      archived: false,
      offline: false,
      synced: false,
      device: null,
      harness: item.harness,
      appLabel: item.harness ? harnessLabel(item.harness, harnesses) : null,
      workspace: item.workspace ?? project?.folders?.[0] ?? null,
      project,
      updatedAt: item.updatedAt,
    })
  }

  return cards
}

/** Filter board cards by registered project id (or NO_PROJECT_FILTER) and free-text query. */
export function filterBoardCards(cards, { projectId = null, query = '', activity = null } = {}) {
  const needle = typeof query === 'string' ? query.trim().toLowerCase() : ''
  return (Array.isArray(cards) ? cards : []).filter((card) => {
    if (projectId === NO_PROJECT_FILTER) {
      if (card.projectId) return false
    } else if (projectId) {
      if (card.projectId !== projectId) return false
    }
    if (activity != null && boardActivity(card) !== activity) return false
    if (!needle) return true
    const fields = [card.title, card.prompt, card.projectLabel, card.workspace, card.appLabel, card.harness, card.device]
    return fields.some((value) => typeof value === 'string' && value.toLowerCase().includes(needle))
  })
}

// Stage is where the person organized the card. Activity is what its chat
// is doing now. A stage override must never hide a request in this filter.
export function boardActivity(card) {
  if (!card?.live || card.archived || card.offline) return null
  if (card.waiting || card.failed) return 'attention'
  if (card.busy) return 'running'
  if (card.unread) return 'unread'
  return null
}

export function countBoardActivity(cards) {
  const counts = { attention: 0, running: 0, unread: 0 }
  for (const card of cards) {
    const activity = boardActivity(card)
    if (activity) counts[activity] += 1
  }
  return counts
}

const byRecency = (a, b) => (b.updatedAt ?? 0) - (a.updatedAt ?? 0) || String(a.id).localeCompare(String(b.id))

function compareReview(a, b) {
  const rank = (card) => card.unread ? 0 : card.live ? 1 : 2
  return rank(a) - rank(b) || byRecency(a, b)
}

function compareAttention(a, b) {
  const rank = (card) => card.waiting ? 0 : card.failed ? 1 : 2
  const diff = rank(a) - rank(b)
  if (diff) return diff
  // Follow the sidebar: unrelated activity such as a rename must not
  // move a blocker below requests that arrived later.
  if (a.waiting && b.waiting) {
    return (a.attention?.since ?? a.updatedAt ?? 0) - (b.attention?.since ?? b.updatedAt ?? 0)
      || String(a.id).localeCompare(String(b.id))
  }
  return a.failed && b.failed ? byRecency(a, b) : 0
}

function compareInProgress(a, b) {
  if (a.busy !== b.busy) return a.busy ? -1 : 1
  if (a.kind !== b.kind) return a.kind === 'chat' ? -1 : 1
  return byRecency(a, b)
}

function comparePending(a, b) {
  if (a.kind !== b.kind) return a.kind === 'backlog' ? -1 : 1
  return byRecency(a, b)
}

const COMPARATORS = {
  pending: comparePending,
  in_progress: compareInProgress,
  review: compareReview,
  settled: byRecency,
}

/** Group board cards into the four ordered column lists. */
export function groupCardsByStage(cards) {
  const columns = { pending: [], in_progress: [], review: [], settled: [] }
  for (const card of Array.isArray(cards) ? cards : []) {
    if (isValidStage(card?.stage)) columns[card.stage].push(card)
  }
  for (const id of STAGE_IDS) {
    columns[id].sort((a, b) => compareAttention(a, b) || COMPARATORS[id](a, b))
  }
  return columns
}

/**
 * Convert a backlog card into the pre-fill payload for New chat: saved prompt
 * (falling back to the card title when no body prompt was saved), registered
 * project id when the folder still exists, optional workspace path, and App id
 * only when that App is currently pickable on this machine.
 */
export function boardStartSeed(card, { harnesses = [], projects = [] } = {}) {
  if (!card || typeof card !== 'object') return { prompt: '', projectId: null, workspace: null, harness: null }
  const prompt = (typeof card.prompt === 'string' && card.prompt.trim()) || (typeof card.title === 'string' && card.title.trim()) || ''
  const byId = card.projectId ? (projects ?? []).find((p) => p?.id === card.projectId) ?? null : null
  const byFolder = !byId && card.workspace
    ? (projects ?? []).find((p) => Array.isArray(p?.folders) && p.folders.includes(card.workspace)) ?? null
    : null
  const project = byId ?? byFolder
  const harnessIds = new Set((harnesses ?? []).map((h) => (typeof h === 'string' ? h : h?.id)).filter(Boolean))
  const harness = card.harness && harnessIds.has(card.harness) ? card.harness : null
  return {
    prompt,
    projectId: project?.id ?? null,
    workspace: project?.folders?.[0] ?? cleanOptionalString(card.workspace),
    harness,
  }
}
