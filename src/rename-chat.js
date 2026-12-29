// The chat-name rules: what the rename dialog accepts, what it does with the
// text around the name, and when there is nothing to save.
//
// The daemon trims the name and keeps its first 200 characters when it stores
// it (the `rename` call in the daemon's composer). The dialog applies the same
// two rules before it asks, so a name the console accepted is one the daemon
// stores unchanged, and the field shows exactly what the user will get.

import { harnessLabel } from './harness-names.js'
import { isNativeChatId } from './state/native-chats.js'

export const MAX_NAME = 200

// The Apps that write titles, for a chat whose machine has not answered yet.
// Its own `honors.titles` decides wherever the App's row is known.
const TITLE_APPS = new Set(['claude', 'codex', 'opencode', 'pi'])

/** The App that can write this chat a new title, by name, or null. */
export function titleWriter(chat, { capabilities = null, lastCapabilities = null, thisDevice = null } = {}) {
  if (!chat?.harness || isNativeChatId(chat.id)) return null
  const elsewhere = chat.executor && chat.executor !== thisDevice
  const apps = (elsewhere ? lastCapabilities?.(chat.executor) : capabilities)?.harnesses
  const row = apps?.find((app) => app.id === chat.harness)
  const writes = apps ? row?.honors?.titles === true : TITLE_APPS.has(chat.harness)
  return writes ? harnessLabel(row ?? chat.harness) : null
}

// The name as it will be saved: the ends trimmed, the spacing inside it as the
// user typed it, and cut to what the daemon keeps. Cut by character, not by
// UTF-16 unit, because the daemon cuts by character: a name ending in an emoji
// would otherwise lose half of it here and keep it there.
export function cleanName(text) {
  const trimmed = String(text ?? '').trim()
  const chars = Array.from(trimmed)
  return chars.length > MAX_NAME ? chars.slice(0, MAX_NAME).join('') : trimmed
}

// What the dialog should do with what is in the field.
//   'generate'  - nothing but whitespace, and the chat's App can write a title
//                 (`writer`): have it write one
//   'empty'     - nothing but whitespace, and no first-message name to go
//                 back to: there is no name to save
//   'restore'   - nothing but whitespace: `value` is the name the chat was
//                 given from its first message (`original`), put back
//   'unchanged' - the name the chat already has: close, write nothing
//   'saveable'  - a new name, and `value` is what will be sent
//
// Comparison is on the cleaned form of both sides, so retyping the current
// name with a stray space is the same name, not a save. The daemon refuses an
// empty name, so an empty field cannot mean "no name"; it means the chat's
// own one (ported from br-sidebar 4160f65 and 8909e98).
export function renameState(current, next, original = null, writer = null) {
  const value = cleanName(next)
  if (!value) {
    if (writer) return { state: 'generate', value }
    const back = cleanName(original)
    if (!back) return { state: 'empty', value }
    if (back === cleanName(current)) return { state: 'unchanged', value: back }
    return { state: 'restore', value: back }
  }
  if (value === cleanName(current)) return { state: 'unchanged', value }
  return { state: 'saveable', value }
}

// The name a list row shows while the console's own record catches up: the
// name just saved, until the record agrees, and the record's own from then on
// (which is the truth, including a change another device made).
export function shownTitle(saved, current) {
  return saved && saved !== current ? saved : current
}

// Whether the record carries the name this save wrote: from then on the record
// is what shows, or the overlay would hide the title that comes next.
export function overlayCarried(entry, title) {
  return entry?.stamp != null && entry.name === title
}

// Whether the one-beat overlay has done its job.
//
// Comparing names alone is not enough: a rename from another device can land
// while this one's save is in flight, so the record never equals the overlay's
// name and the row would keep the local name indefinitely. The rename call
// answers with the session it wrote, stamp included, so the overlay carries
// that stamp: once the console's own record is newer than the ack, the
// daemon has said something later than this save and the overlay is stale
// whatever the names say.
export function overlayStale(ack, record) {
  // No stamp on either side is not a comparison: null must not read as zero,
  // or "we never learned the ack's stamp" would clear the overlay at once.
  if (ack == null || ack === '' || record == null || record === '') return false
  const a = Number(ack)
  const r = Number(record)
  if (!Number.isFinite(a) || !Number.isFinite(r)) return false
  return r > a
}
