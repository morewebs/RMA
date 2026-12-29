// Inline review annotations for "Changes in this chat".
//
// Reviewers reading a reported file diff can attach draft comments to one line
// or a line range without leaving the modal, then send the whole batch into the
// active chat's composer as structured Markdown with exact file:L# anchors and
// fenced diff excerpts. Pure helpers with optional sessionStorage persistence;
// every rule runs without a DOM.

import { pathKey } from './changes.js'
import { composerChatId } from './composer-scope.js'

const STORAGE_PREFIX = 'openremote-diff-annotations:'
const MAX_EXCERPT_LINES = 12
const MAX_EXCERPT_CHARS = 1200

function defaultStorage() {
  try {
    return globalThis.sessionStorage ?? null
  } catch {
    return null
  }
}

function normalizeSide(side) {
  return side === 'left' ? 'left' : 'right'
}

function normalizeLine(value, fallback = 1) {
  const n = Number(value)
  if (!Number.isFinite(n) || n < 1) return fallback
  return Math.floor(n)
}

function normalizePartIndex(value) {
  const n = Number(value)
  if (!Number.isFinite(n) || n < 0) return 0
  return Math.floor(n)
}

function normalizeExcerpt(value) {
  if (typeof value !== 'string') return ''
  const trimmed = value.replace(/\r\n/g, '\n').replace(/\n+$/g, '')
  if (!trimmed.trim()) return ''
  const lines = trimmed.split('\n').slice(0, MAX_EXCERPT_LINES)
  const joined = lines.join('\n')
  if (joined.length <= MAX_EXCERPT_CHARS) return joined
  return `${joined.slice(0, MAX_EXCERPT_CHARS - 3)}...`
}

function makeId(now, count) {
  return `ann-${now}-${count}-${Math.random().toString(36).slice(2, 7)}`
}

/**
 * Assign 1-based line numbers to split diff rows (`{ left, right }`).
 *
 * Rows come from `diff.js` / `changes.js` where `kind` is `'del'`, `'add'`,
 * `'same'`, or `null` (that side is absent on this row). Numbers count lines
 * reported in the snippet (or the whole file for a Write report).
 */
export function numberDiffRows(rows) {
  let left = 0
  let right = 0
  return (Array.isArray(rows) ? rows : []).map((row, index) => {
    const hasLeft = row?.left?.kind != null
    const hasRight = row?.right?.kind != null
    if (hasLeft) left += 1
    if (hasRight) right += 1
    return {
      index,
      row,
      leftLine: hasLeft ? left : null,
      rightLine: hasRight ? right : null,
    }
  })
}

/**
 * Build a compact unified-style diff excerpt covering `[startRowIndex, endRowIndex]`
 * with optional surrounding context rows, capped for prompt readability.
 */
export function buildHunkExcerpt(numberedRows, startRowIndex, endRowIndex = startRowIndex, context = 1) {
  const list = Array.isArray(numberedRows) ? numberedRows : []
  if (!list.length) return ''
  const rawStart = Math.max(0, Math.min(list.length - 1, Math.floor(Number(startRowIndex) || 0)))
  const rawEnd = Math.max(0, Math.min(list.length - 1, Math.floor(Number(endRowIndex) || rawStart)))
  const lo = Math.max(0, Math.min(rawStart, rawEnd) - Math.max(0, Math.floor(context)))
  const hi = Math.min(list.length - 1, Math.max(rawStart, rawEnd) + Math.max(0, Math.floor(context)))
  const out = []
  for (let i = lo; i <= hi; i += 1) {
    const entry = list[i]
    const row = entry?.row ?? entry
    if (!row) continue
    const leftKind = row.left?.kind ?? null
    const rightKind = row.right?.kind ?? null
    if (leftKind === 'same' && rightKind === 'same') {
      out.push(`  ${row.right.text ?? ''}`)
    } else {
      if (leftKind === 'del') out.push(`- ${row.left.text ?? ''}`)
      if (rightKind === 'add') out.push(`+ ${row.right.text ?? ''}`)
    }
    if (out.length >= MAX_EXCERPT_LINES) break
  }
  return normalizeExcerpt(out.join('\n'))
}

/** Format a single line or inclusive range anchor (`path:L12` or `path:L12-L18`). */
export function formatLineAnchor(filePath, startLine, endLine = startLine) {
  const path = String(filePath ?? '').trim()
  const a = normalizeLine(startLine, 1)
  const b = normalizeLine(endLine, a)
  const lo = Math.min(a, b)
  const hi = Math.max(a, b)
  return lo === hi ? `${path}:L${lo}` : `${path}:L${lo}-L${hi}`
}

/** Repair a single stored or drafted annotation, or return null if invalid. */
export function normalizeAnnotation(raw, { now = Date.now(), fallbackId = null } = {}) {
  if (!raw || typeof raw !== 'object') return null
  const filePath = typeof raw.filePath === 'string' ? raw.filePath.trim() : ''
  const body = typeof raw.body === 'string' ? raw.body.trim() : ''
  const id = typeof raw.id === 'string' && raw.id.trim() ? raw.id.trim() : fallbackId
  if (!filePath || !body || !id) return null
  const a = normalizeLine(raw.startLine, 1)
  const b = normalizeLine(raw.endLine, a)
  const startLine = Math.min(a, b)
  const endLine = Math.max(a, b)
  const createdAt = typeof raw.createdAt === 'number' && Number.isFinite(raw.createdAt) ? raw.createdAt : now
  const updatedAt = typeof raw.updatedAt === 'number' && Number.isFinite(raw.updatedAt) ? raw.updatedAt : createdAt
  return {
    id,
    filePath,
    fileKey: pathKey(filePath),
    partIndex: normalizePartIndex(raw.partIndex),
    startLine,
    endLine,
    side: normalizeSide(raw.side),
    hunkExcerpt: normalizeExcerpt(raw.hunkExcerpt),
    body,
    createdAt,
    updatedAt,
  }
}

/** Add a new line or line-range annotation. Returns the input list unchanged on blank path or body. */
export function addAnnotation(list, draft, { now = Date.now(), id = null } = {}) {
  const current = Array.isArray(list) ? list : []
  const next = normalizeAnnotation(draft, {
    now,
    fallbackId: id ?? makeId(now, current.length + 1),
  })
  if (!next) return current
  return [...current, next]
}

/** Edit an existing annotation's body or line range. Blank body leaves the list unchanged. */
export function updateAnnotation(list, id, patch, { now = Date.now() } = {}) {
  const current = Array.isArray(list) ? list : []
  if (!id || !patch || typeof patch !== 'object') return current
  const index = current.findIndex((item) => item?.id === id)
  if (index < 0) return current
  const existing = current[index]
  const body = Object.hasOwn(patch, 'body') ? String(patch.body ?? '').trim() : existing.body
  if (!body) return current
  const rawStart = Object.hasOwn(patch, 'startLine') ? normalizeLine(patch.startLine, existing.startLine) : existing.startLine
  const rawEnd = Object.hasOwn(patch, 'endLine') ? normalizeLine(patch.endLine, rawStart) : existing.endLine
  const updated = {
    ...existing,
    startLine: Math.min(rawStart, rawEnd),
    endLine: Math.max(rawStart, rawEnd),
    side: Object.hasOwn(patch, 'side') ? normalizeSide(patch.side) : existing.side,
    hunkExcerpt: Object.hasOwn(patch, 'hunkExcerpt') ? normalizeExcerpt(patch.hunkExcerpt) : existing.hunkExcerpt,
    body,
    updatedAt: now,
  }
  const copy = current.slice()
  copy[index] = updated
  return copy
}

/** Remove one annotation by id. Returns the input list when nothing matched. */
export function removeAnnotation(list, id) {
  const current = Array.isArray(list) ? list : []
  if (!id) return current
  const next = current.filter((item) => item?.id !== id)
  return next.length === current.length ? current : next
}

/** Clear all draft annotations, or only those belonging to `filePath`. */
export function clearAnnotations(list, filePath = null) {
  const current = Array.isArray(list) ? list : []
  if (!current.length) return current
  if (!filePath) return []
  const key = pathKey(filePath)
  const next = current.filter((item) => item?.fileKey !== key)
  return next.length === current.length ? current : next
}

function compareAnnotations(a, b) {
  return (
    a.partIndex - b.partIndex ||
    a.startLine - b.startLine ||
    a.endLine - b.endLine ||
    (a.side === b.side ? 0 : a.side === 'left' ? -1 : 1) ||
    a.createdAt - b.createdAt ||
    String(a.id).localeCompare(String(b.id))
  )
}

/** Group annotations by normalized file path, sorted deterministically by file and line. */
export function groupAnnotationsByFile(list) {
  const byKey = new Map()
  for (const item of Array.isArray(list) ? list : []) {
    if (!item || !item.fileKey) continue
    let group = byKey.get(item.fileKey)
    if (!group) {
      group = { fileKey: item.fileKey, filePath: item.filePath, items: [] }
      byKey.set(item.fileKey, group)
    }
    group.items.push(item)
  }
  return [...byKey.values()]
    .map((group) => ({ ...group, items: group.items.slice().sort(compareAnnotations) }))
    .sort((a, b) => (a.fileKey < b.fileKey ? -1 : a.fileKey > b.fileKey ? 1 : 0))
}

/** Count draft annotations overall, or for one file when `filePath` is supplied. */
export function countAnnotations(list, filePath = null) {
  const current = Array.isArray(list) ? list : []
  if (!filePath) return current.length
  const key = pathKey(filePath)
  let count = 0
  for (const item of current) {
    if (item?.fileKey === key) count += 1
  }
  return count
}

/**
 * Annotations rendered directly below a split diff row. Range annotations
 * attach under their `endLine` so the reader sees the whole annotated block
 * before reading the comment.
 */
export function annotationsForRow(list, fileKey, partIndex, leftLine, rightLine) {
  const matches = []
  for (const item of Array.isArray(list) ? list : []) {
    if (!item || item.fileKey !== fileKey || item.partIndex !== partIndex) continue
    if (item.side === 'left' && leftLine != null && item.endLine === leftLine) matches.push(item)
    else if (item.side === 'right' && rightLine != null && item.endLine === rightLine) matches.push(item)
  }
  return matches.sort(compareAnnotations)
}

/** Choose a backtick fence longer than any backtick run inside `text`. */
function fenceFor(text) {
  let longest = 2
  for (const match of String(text).matchAll(/`+/g)) {
    if (match[0].length > longest) longest = match[0].length
  }
  return '`'.repeat(longest + 1)
}

function plural(count, singular) {
  return `${count} ${singular}${count === 1 ? '' : 's'}`
}

/**
 * Format draft annotations into structured Markdown ready for an agent prompt,
 * grouped by file with exact `path:L12` / `path:L12-L18` anchors and fenced
 * diff excerpts.
 */
export function formatAnnotationsMarkdown(list) {
  const groups = groupAnnotationsByFile(list)
  if (!groups.length) return ''
  const total = groups.reduce((sum, group) => sum + group.items.length, 0)
  const lines = [
    `Please review and address these inline diff comments (${plural(total, 'comment')} across ${plural(groups.length, 'file')}):`,
  ]
  for (const group of groups) {
    lines.push('', `### \`${group.filePath}\``)
    for (const item of group.items) {
      const anchor = formatLineAnchor(item.filePath, item.startLine, item.endLine)
      const sideLabel = item.side === 'left' ? ' (old side)' : ''
      lines.push('', `- **\`${anchor}\`**${sideLabel}`)
      if (item.hunkExcerpt) {
        const fence = fenceFor(item.hunkExcerpt)
        lines.push(`  ${fence}diff`)
        for (const diffLine of item.hunkExcerpt.split('\n')) {
          lines.push(`  ${diffLine}`)
        }
        lines.push(`  ${fence}`)
      }
      for (const bodyLine of item.body.split('\n')) {
        lines.push(`  ${bodyLine}`)
      }
    }
  }
  return lines.join('\n')
}

/**
 * Append formatted review comments to an existing composer draft without
 * losing unsaved text or duplicating an identical trailing block.
 */
export function mergeAnnotationsIntoDraft(existing, formatted) {
  const incoming = typeof formatted === 'string' ? formatted.trim() : ''
  const current = typeof existing === 'string' ? existing : ''
  if (!incoming) return current
  const trimmedCurrent = current.trimEnd()
  if (!trimmedCurrent) return incoming
  if (trimmedCurrent === incoming || trimmedCurrent.endsWith(`\n\n${incoming}`)) return current
  return `${trimmedCurrent}\n\n${incoming}`
}

/**
 * Deliver formatted Markdown into the chat's active composer. Uses the live
 * focused inserter when it belongs to `chatId` (so split-pane scoped keys and
 * textarea focus come along), and falls back to the shared draft store keyed
 * by `chatId`. `after` is the room left for the person's own words.
 */
export function deliverAnnotationsToChat(chatId, markdown, { inserterKey, insertToComposer, drafts, after = '' }) {
  const incoming = typeof markdown === 'string' ? markdown.trim() : ''
  if (!chatId || !incoming) return false
  const activeKey = typeof inserterKey === 'function' ? inserterKey() : null
  if (activeKey && composerChatId(activeKey) === chatId) {
    const existing = drafts?.read?.(activeKey) ?? ''
    const merged = mergeAnnotationsIntoDraft(existing, incoming)
    if (merged === existing) return true
    if (typeof insertToComposer === 'function' && insertToComposer(incoming + after)) return true
    drafts?.write?.(activeKey, merged + after)
    return true
  }
  if (typeof drafts?.write === 'function') {
    drafts.write(chatId, (prev) => {
      const merged = mergeAnnotationsIntoDraft(prev, incoming)
      return merged === (prev ?? '') ? merged : merged + after
    })
    return true
  }
  return false
}

/** Load one chat's draft annotations from sessionStorage with safe fallback. */
export function loadAnnotations(chatId, storage = defaultStorage()) {
  if (!chatId || !storage) return []
  try {
    const parsed = JSON.parse(storage.getItem(STORAGE_PREFIX + chatId) ?? '[]')
    if (!Array.isArray(parsed)) return []
    const out = []
    for (const raw of parsed) {
      const clean = normalizeAnnotation(raw)
      if (clean) out.push(clean)
    }
    return out
  } catch {
    return []
  }
}

/** Persist one chat's draft annotations to sessionStorage, removing when empty. */
export function saveAnnotations(chatId, list, storage = defaultStorage()) {
  if (!chatId || !storage) return false
  try {
    const items = Array.isArray(list) ? list : []
    if (items.length === 0) storage.removeItem(STORAGE_PREFIX + chatId)
    else storage.setItem(STORAGE_PREFIX + chatId, JSON.stringify(items))
    return true
  } catch {
    return false
  }
}
