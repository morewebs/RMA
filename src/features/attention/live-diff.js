// The diff of one file write, from the tool's own input: a line-by-line
// longest common subsequence, in hunks with three lines of context, with
// limits past which only the counts are kept. Pure.

export const CONTEXT_LINES = 3
export const MAX_DIFF_BYTES = 200 * 1024
export const MAX_DIFF_LINES = 4000
export const MAX_DIFF_CELLS = 1_000_000
export const MAX_DIFFS_PER_CHAT = 50
export const DIFF_TTL_MS = 3_600_000

export function diffLines(text) {
  const lines = String(text ?? '').replace(/\r\n/g, '\n').split('\n')
  if (lines.at(-1) === '') lines.pop()
  return lines
}

const encoder = new TextEncoder()
const bytes = (text) => encoder.encode(String(text ?? '')).length

export function tooLargeToDiff(before, after) {
  if (bytes(before) + bytes(after) > MAX_DIFF_BYTES) return true
  const old = diffLines(before).length
  const next = diffLines(after).length
  return old + next > MAX_DIFF_LINES || old * next > MAX_DIFF_CELLS
}

/** Every line of both sides in order, as `same`, `del` or `add`. */
export function lineRows(before, after) {
  const a = diffLines(before)
  const b = diffLines(after)
  const width = b.length + 1
  // common[i][j]: the longest common run of a[i..] and b[j..].
  const common = new Uint32Array((a.length + 1) * width)
  for (let i = a.length - 1; i >= 0; i--) {
    for (let j = b.length - 1; j >= 0; j--) {
      common[i * width + j] = a[i] === b[j]
        ? common[(i + 1) * width + j + 1] + 1
        : Math.max(common[(i + 1) * width + j], common[i * width + j + 1])
    }
  }
  const rows = []
  let i = 0
  let j = 0
  while (i < a.length || j < b.length) {
    if (i < a.length && j < b.length && a[i] === b[j]) {
      rows.push({ kind: 'same', text: a[i] })
      i += 1
      j += 1
    } else if (i < a.length && (j >= b.length || common[(i + 1) * width + j] >= common[i * width + j + 1])) {
      rows.push({ kind: 'del', text: a[i++] })
    } else {
      rows.push({ kind: 'add', text: b[j++] })
    }
  }
  return rows
}

// Past the limits: lines the other side does not have, blank ones aside.
function fallbackCounts(before, after) {
  const old = diffLines(before)
  const next = diffLines(after)
  const oldSet = new Set(old)
  const nextSet = new Set(next)
  return {
    added: next.filter((line) => line && !oldSet.has(line)).length,
    removed: old.filter((line) => line && !nextSet.has(line)).length,
  }
}

function hunksOf(rows) {
  const hunks = []
  let end = -1
  rows.forEach((row, at) => {
    if (row.kind === 'same') return
    const from = Math.max(0, at - CONTEXT_LINES)
    const to = Math.min(rows.length, at + CONTEXT_LINES + 1)
    // Hunks whose context touches or overlaps are one.
    if (hunks.length && from <= end) hunks.at(-1).to = to
    else hunks.push({ from, to })
    end = to
  })
  return hunks.map(({ from, to }) => rows.slice(from, to))
}

function editDiff(before, after) {
  if (tooLargeToDiff(before, after)) return { ...fallbackCounts(before, after), tooLarge: true, hunks: [] }
  const rows = lineRows(before, after)
  return {
    added: rows.filter((row) => row.kind === 'add').length,
    removed: rows.filter((row) => row.kind === 'del').length,
    tooLarge: false,
    hunks: hunksOf(rows),
  }
}

const EDITS = new Set(['Edit', 'MultiEdit', 'Write', 'edit', 'write', 'multiedit'])

/** `{ path, added, removed, tooLarge, isNewFile, hunks }`, or null when there is nothing to show. */
export function fileDiff(tool, input) {
  const path = input?.file_path ?? input?.path
  if (!EDITS.has(tool) || typeof path !== 'string' || !path) return null
  let diff
  if (typeof input.content === 'string') {
    const lines = diffLines(input.content)
    const tooLarge = bytes(input.content) > MAX_DIFF_BYTES || lines.length > MAX_DIFF_LINES
    diff = {
      added: lines.length, removed: 0, tooLarge, isNewFile: true,
      hunks: tooLarge || !lines.length ? [] : [lines.map((text) => ({ kind: 'add', text }))],
    }
  } else {
    const edits = (Array.isArray(input.edits) ? input.edits : [input]).flatMap((edit) => {
      const before = edit?.old_string ?? edit?.oldText
      const after = edit?.new_string ?? edit?.newText
      return typeof before === 'string' && typeof after === 'string' && (before || after) ? [editDiff(before, after)] : []
    })
    const tooLarge = edits.some((edit) => edit.tooLarge)
    diff = {
      added: edits.reduce((sum, edit) => sum + edit.added, 0),
      removed: edits.reduce((sum, edit) => sum + edit.removed, 0),
      tooLarge,
      isNewFile: false,
      hunks: tooLarge ? [] : edits.flatMap((edit) => edit.hunks),
    }
  }
  return diff.added || diff.removed ? { path, ...diff } : null
}

/**
 * The latest diffs of each chat, for a surface that does not hold the
 * transcript. A chat keeps at most 50, and forgets them all an hour after the
 * last new one, or when it ends. One timer per chat, no polling.
 */
export function createDiffRing({
  max = MAX_DIFFS_PER_CHAT,
  ttlMs = DIFF_TTL_MS,
  setTimer = (fn, ms) => setTimeout(fn, ms),
  clearTimer = (id) => clearTimeout(id),
} = {}) {
  const chats = new Map()
  const clear = (chatId) => {
    const chat = chats.get(chatId)
    if (chat) clearTimer(chat.timer)
    chats.delete(chatId)
  }
  return {
    push(chatId, diff) {
      const list = [...(chats.get(chatId)?.list ?? []), diff].slice(-max)
      clear(chatId)
      chats.set(chatId, { list, timer: setTimer(() => chats.delete(chatId), ttlMs) })
    },
    latest: (chatId) => chats.get(chatId)?.list.at(-1) ?? null,
    find: (chatId, id) => chats.get(chatId)?.list.find((diff) => diff.id === id) ?? null,
    size: (chatId) => chats.get(chatId)?.list.length ?? 0,
    clear,
  }
}
