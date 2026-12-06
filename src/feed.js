// Daily Shipping Feed aggregation, chronological day grouping (`Today`,
// `Yesterday`, ISO dates), project/App/search filtering, and safe external URL
// sanitization.

export const FEED_STORAGE_KEY = 'openremote-shipping-feed-filters'

export const FEED_KINDS = Object.freeze([
  { id: 'all', label: 'All activity' },
  { id: 'chat', label: 'Chats & PRs' },
  { id: 'automation', label: 'Automations' },
  { id: 'task', label: 'Settled tasks' },
])

function defaultStorage() {
  try {
    return globalThis.localStorage ?? null
  } catch {
    return null
  }
}

function cleanString(value) {
  return typeof value === 'string' ? value.trim() : ''
}

export function safeExternalUrl(raw) {
  const value = cleanString(raw)
  if (!value || /[\u0000-\u001F\u007F]/.test(value)) return ''
  try {
    const parsed = new URL(value)
    if (parsed.protocol !== 'https:' && parsed.protocol !== 'http:') return ''
    return parsed.href
  } catch {
    return ''
  }
}

function toTimestamp(raw) {
  if (typeof raw === 'number' && Number.isFinite(raw) && raw > 0) return raw
  if (typeof raw === 'string' && raw.trim()) {
    const parsed = Date.parse(raw.trim())
    if (Number.isFinite(parsed) && parsed > 0) return parsed
  }
  return 0
}

function normalizeCommits(rawCommits) {
  if (!Array.isArray(rawCommits)) return []
  const out = []
  for (const entry of rawCommits) {
    if (typeof entry === 'string' && entry.trim()) {
      out.push({ sha: entry.trim().slice(0, 12), message: '' })
      continue
    }
    if (!entry || typeof entry !== 'object') continue
    const sha = cleanString(entry.sha || entry.hash || entry.id).slice(0, 12)
    const message = cleanString(entry.message || entry.subject || entry.title)
    if (!sha && !message) continue
    out.push({ sha, message })
  }
  return out
}

export function normalizeFeedItem(raw) {
  if (!raw || typeof raw !== 'object') return null
  const title = cleanString(raw.title || raw.name)
  if (!title) return null
  const kindRaw = cleanString(raw.kind).toLowerCase()
  const kind = ['chat', 'automation', 'task'].includes(kindRaw) ? kindRaw : 'chat'
  const completedAt = toTimestamp(
    raw.completedAt ?? raw.completed_at ?? raw.updatedAt ?? raw.updated_at ?? raw.finishedAt,
  )
  if (!completedAt) return null
  const commits = normalizeCommits(raw.commits)
  const prUrl = safeExternalUrl(raw.prUrl ?? raw.pr_url ?? raw.url)
  const prLabel = cleanString(raw.prLabel ?? raw.pr_label) || (prUrl ? 'Pull Request' : '')

  return {
    id: cleanString(raw.id) || `${kind}:${completedAt}:${title.slice(0, 24)}`,
    kind,
    title,
    summary: cleanString(raw.summary || raw.description || raw.result),
    completedAt,
    projectId: cleanString(raw.projectId ?? raw.project_id) || null,
    projectName: cleanString(raw.projectName ?? raw.project_name) || '',
    appId: cleanString(raw.appId ?? raw.harness_id ?? raw.harness) || null,
    appName: cleanString(raw.appName ?? raw.app_name) || '',
    chatId: cleanString(raw.chatId ?? raw.chat_id) || null,
    commits,
    prUrl,
    prLabel,
    diffAvailable: Boolean(raw.diffAvailable ?? raw.diff_available ?? commits.length > 0),
    status: cleanString(raw.status) || 'completed',
  }
}

/**
 * Aggregate completed chats with commits/PRs, completed automation runs, and
 * settled board tasks into one chronological shipping stream (newest first).
 */
export function buildShippingFeed({
  chats = [],
  automations = [],
  boardTasks = [],
} = {}) {
  const seen = new Set()
  const items = []

  const pushUnique = (item) => {
    if (!item || seen.has(item.id)) return
    seen.add(item.id)
    items.push(item)
  }

  for (const chat of Array.isArray(chats) ? chats : []) {
    if (!chat || typeof chat !== 'object') continue
    const commits = normalizeCommits(chat.commits)
    const prUrl = safeExternalUrl(chat.prUrl ?? chat.pr_url)
    const status = cleanString(chat.status).toLowerCase()
    const shipped =
      commits.length > 0 ||
      Boolean(prUrl) ||
      Boolean(chat.archived) ||
      status === 'done' ||
      status === 'completed' ||
      status === 'settled'
    if (!shipped) continue
    pushUnique(
      normalizeFeedItem({
        id: `chat:${chat.id ?? chat.chatId ?? chat.title}`,
        kind: 'chat',
        title: chat.title || 'Untitled chat',
        summary: chat.summary || chat.lastMessage || '',
        completedAt: chat.completedAt ?? chat.completed_at ?? chat.updatedAt ?? chat.updated_at,
        projectId: chat.projectId ?? chat.project_id,
        projectName: chat.projectName ?? chat.project_name,
        appId: chat.appId ?? chat.harness,
        appName: chat.appName ?? chat.app_name,
        chatId: chat.id ?? chat.chatId,
        commits,
        prUrl,
        prLabel: chat.prLabel ?? chat.pr_label,
        diffAvailable: Boolean(chat.diffAvailable ?? chat.hasDiff ?? commits.length > 0),
        status: status || 'completed',
      }),
    )
  }

  for (const run of Array.isArray(automations) ? automations : []) {
    if (!run || typeof run !== 'object') continue
    const status = cleanString(run.status).toLowerCase()
    if (status && !['completed', 'done', 'ok', 'success', 'succeeded'].includes(status)) {
      continue
    }
    pushUnique(
      normalizeFeedItem({
        id: `automation:${run.id ?? run.runId ?? run.name}`,
        kind: 'automation',
        title: run.name || run.title || 'Automation run',
        summary: run.summary || run.outputSummary || '',
        completedAt: run.completedAt ?? run.completed_at ?? run.finishedAt ?? run.updatedAt,
        projectId: run.projectId ?? run.project_id,
        projectName: run.projectName ?? run.project_name,
        appId: run.appId ?? run.harness,
        appName: run.appName ?? run.app_name,
        chatId: run.chatId ?? run.chat_id,
        commits: run.commits,
        prUrl: run.prUrl ?? run.pr_url,
        prLabel: run.prLabel ?? run.pr_label,
        diffAvailable: Boolean(run.diffAvailable ?? run.hasDiff),
        status: 'completed',
      }),
    )
  }

  for (const task of Array.isArray(boardTasks) ? boardTasks : []) {
    if (!task || typeof task !== 'object') continue
    const stage = cleanString(task.stage || task.status).toLowerCase()
    if (stage && stage !== 'settled' && stage !== 'done') continue
    pushUnique(
      normalizeFeedItem({
        id: `task:${task.id ?? task.title}`,
        kind: 'task',
        title: task.title || 'Settled task',
        summary: task.summary || task.prompt || '',
        completedAt: task.settledAt ?? task.settled_at ?? task.updatedAt ?? task.updated_at,
        projectId: task.projectId ?? task.project_id,
        projectName: task.projectName ?? task.project_name,
        appId: task.appId ?? task.harness,
        appName: task.appName ?? task.app_name,
        chatId: task.chatId ?? task.chat_id,
        commits: task.commits,
        prUrl: task.prUrl ?? task.pr_url,
        prLabel: task.prLabel ?? task.pr_label,
        diffAvailable: Boolean(task.diffAvailable ?? task.hasDiff),
        status: 'settled',
      }),
    )
  }

  items.sort((a, b) => b.completedAt - a.completedAt || a.id.localeCompare(b.id))
  return items
}

export function dateKeyFromMs(ms, { utc = false } = {}) {
  const d = new Date(ms)
  const y = utc ? d.getUTCFullYear() : d.getFullYear()
  const m = String((utc ? d.getUTCMonth() : d.getMonth()) + 1).padStart(2, '0')
  const day = String(utc ? d.getUTCDate() : d.getDate()).padStart(2, '0')
  return `${y}-${m}-${day}`
}

export function formatDayGroupLabel(dateKey, nowMs = Date.now(), { utc = false } = {}) {
  const todayKey = dateKeyFromMs(nowMs, { utc })
  if (dateKey === todayKey) return 'Today'
  const yesterdayKey = dateKeyFromMs(nowMs - 86_400_000, { utc })
  if (dateKey === yesterdayKey) return 'Yesterday'
  return dateKey
}

export function formatFeedClock(ms, { utc = false } = {}) {
  const d = new Date(ms)
  const hh = String(utc ? d.getUTCHours() : d.getHours()).padStart(2, '0')
  const mm = String(utc ? d.getUTCMinutes() : d.getMinutes()).padStart(2, '0')
  return `${hh}:${mm}`
}

export function filterFeedItems(
  items = [],
  { kind = 'all', projectId = 'all', appId = 'all', query = '' } = {},
) {
  const needle = cleanString(query).toLowerCase()
  return (Array.isArray(items) ? items : []).filter((item) => {
    if (!item?.id) return false
    if (kind !== 'all' && item.kind !== kind) return false
    if (projectId !== 'all' && item.projectId !== projectId) return false
    if (appId !== 'all' && item.appId !== appId) return false
    if (!needle) return true
    const haystack = [
      item.title,
      item.summary,
      item.projectName,
      item.appName,
      item.appId,
      item.prLabel,
      ...item.commits.flatMap((c) => [c.sha, c.message]),
    ]
    return haystack.some((val) => typeof val === 'string' && val.toLowerCase().includes(needle))
  })
}

export function groupFeedByDay(items = [], { now = Date.now(), utc = false } = {}) {
  const sorted = (Array.isArray(items) ? items : [])
    .slice()
    .sort((a, b) => b.completedAt - a.completedAt || a.id.localeCompare(b.id))

  const groups = new Map()
  for (const item of sorted) {
    const key = dateKeyFromMs(item.completedAt, { utc })
    if (!groups.has(key)) {
      groups.set(key, {
        dateKey: key,
        label: formatDayGroupLabel(key, now, { utc }),
        items: [],
      })
    }
    groups.get(key).items.push(item)
  }
  return [...groups.values()]
}

export function collectFeedProjects(items = []) {
  const map = new Map()
  for (const item of Array.isArray(items) ? items : []) {
    if (!item?.projectId) continue
    if (!map.has(item.projectId)) {
      map.set(item.projectId, {
        id: item.projectId,
        name: item.projectName || item.projectId,
      })
    }
  }
  return [...map.values()].sort((a, b) => a.name.localeCompare(b.name))
}

export function collectFeedApps(items = []) {
  const map = new Map()
  for (const item of Array.isArray(items) ? items : []) {
    if (!item?.appId) continue
    if (!map.has(item.appId)) {
      map.set(item.appId, {
        id: item.appId,
        name: item.appName || item.appId,
      })
    }
  }
  return [...map.values()].sort((a, b) => a.name.localeCompare(b.name))
}

export function loadFeedFilterPrefs(storage = defaultStorage()) {
  if (!storage) return { kind: 'all', projectId: 'all', appId: 'all' }
  try {
    const parsed = JSON.parse(storage.getItem(FEED_STORAGE_KEY) ?? '{}')
    const kind = FEED_KINDS.some((k) => k.id === parsed?.kind) ? parsed.kind : 'all'
    return {
      kind,
      projectId: cleanString(parsed?.projectId) || 'all',
      appId: cleanString(parsed?.appId) || 'all',
    }
  } catch {
    return { kind: 'all', projectId: 'all', appId: 'all' }
  }
}

export function saveFeedFilterPrefs(prefs, storage = defaultStorage()) {
  if (!storage) return false
  try {
    storage.setItem(
      FEED_STORAGE_KEY,
      JSON.stringify({
        kind: prefs?.kind ?? 'all',
        projectId: prefs?.projectId ?? 'all',
        appId: prefs?.appId ?? 'all',
      }),
    )
    return true
  } catch {
    return false
  }
}
