// The way from a board card to its chat. Start chat puts the card's text in
// New chat; the card is linked only when a chat really starts from that text.
// An emptied or rewritten draft lets the card go, so it stays in Pending.

import { linkBacklogChat, loadBoardState, saveBoardState } from './board.js'
import { composerDrafts } from './composer-drafts.js'
import { carryAppDraft } from './app-selection.js'
import { heldSlot } from './outbox.js'

const KEY = 'openremote-board-draft:'

/** Told when the board changed outside its page: a chat was linked to a card. */
const boardListeners = new Set()
export const onBoardLinked = (listener) => {
  boardListeners.add(listener)
  return () => boardListeners.delete(listener)
}

const words = (text) => new Set(String(text).toLowerCase().match(/[\p{L}\p{N}]+/gu) ?? [])

/** Whether `text` is still about the card's prompt after the person edited it. */
export function stillAbout(prompt, text) {
  const asked = words(prompt)
  if (!asked.size) return String(text).includes(String(prompt).trim())
  const kept = words(text)
  let same = 0
  for (const word of asked) if (kept.has(word)) same += 1
  return same * 3 >= asked.size
}

export function createBoardDrafts({ drafts, storage, link }) {
  // The last text of each draft: a send empties it before the chat opens.
  const latest = new Map()
  const read = (key) => {
    try {
      const entry = JSON.parse(storage?.getItem(KEY + key) ?? 'null')
      return entry?.cardId && typeof entry.prompt === 'string' ? entry : null
    } catch {
      return null
    }
  }
  const forget = (key) => {
    latest.delete(key)
    try { storage?.removeItem(KEY + key) } catch { /* Storage may be denied. */ }
  }
  const watch = (key) => {
    latest.set(key, drafts.read(key))
    const stop = drafts.subscribe(() => {
      if (!latest.has(key)) return stop()
      // The card's text is on its way, and what is typed now is another message.
      if (drafts.read(heldSlot(key))) return
      const text = drafts.read(key)
      if (text.trim()) return latest.set(key, text)
      // A send empties the draft and opens its chat in one go. Emptied and
      // nothing opened: the person dropped it.
      setTimeout(() => { if (latest.has(key) && !drafts.read(key).trim() && !drafts.read(heldSlot(key))) forget(key) })
    })
  }
  // After a reload the drafts are back, so their cards are followed again.
  try {
    for (let i = 0; i < (storage?.length ?? 0); i += 1) {
      const key = storage.key(i)
      if (key?.startsWith(KEY)) watch(key.slice(KEY.length))
    }
  } catch { /* Storage may be denied. */ }
  return {
    /** Put a card's text in the draft at `key`, and remember whose it is. */
    start(key, cardId, prompt) {
      const before = read(key)
      const now = drafts.read(key)
      // Another card's text nobody touched makes room for this one.
      const base = before && now.trim() === before.prompt.trim() ? '' : now
      drafts.write(key, carryAppDraft(base, prompt))
      try { storage?.setItem(KEY + key, JSON.stringify({ cardId, prompt })) } catch { /* Storage may be denied. */ }
      if (!latest.has(key)) watch(key)
      latest.set(key, drafts.read(key))
    },
    /** A chat opened from the draft at `key`: it does the card's work. */
    opened(key, chatId) {
      const entry = read(key)
      if (!entry) return
      const text = latest.get(key)
      forget(key)
      if (text === undefined || stillAbout(entry.prompt, text)) link(entry.cardId, chatId)
    },
  }
}

let storage
try { storage = globalThis.sessionStorage } catch { /* Storage may be denied entirely. */ }
export const boardDrafts = createBoardDrafts({
  drafts: composerDrafts,
  storage,
  link(cardId, chatId) {
    const before = loadBoardState()
    const next = linkBacklogChat(before, cardId, chatId)
    if (next === before) return
    saveBoardState(next)
    for (const listener of boardListeners) listener()
  },
})
