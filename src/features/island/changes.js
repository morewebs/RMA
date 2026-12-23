// The files the turn in front has changed, newest first. Pure.

import { fileChangeCards } from '../../file-change-card.js'

export const MAX_FILES = 12
/** What one card draws; the chat itself shows the rest. */
export const MAX_LINES = 400

export function turnChanges(chat) {
  const timeline = chat?.timeline ?? []
  const from = timeline.findLastIndex((item) => item.kind === 'message' && item.role === 'user')
  const files = timeline.slice(from + 1)
    .filter((item) => item.kind === 'tool')
    .flatMap((item) => fileChangeCards(item).map((file, i) => ({ ...file, key: `${item.id ?? item.seq ?? ''}:${i}` })))
    .filter((file) => !file.failed && (file.added || file.removed))
  return {
    added: files.reduce((sum, file) => sum + file.added, 0),
    removed: files.reduce((sum, file) => sum + file.removed, 0),
    // One file edited twice is two changes to it, and one file.
    files: new Set(files.map((file) => file.path)).size,
    list: files.reverse().slice(0, MAX_FILES),
  }
}
