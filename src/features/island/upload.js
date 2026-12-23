// The drop's timings, targets and words. Pure.

import { t } from '../../i18n/index.js'

export const LEAVE_MS = 800
export const NOTE_MS = 2400
/** How long the shell has to say what was dropped. */
export const ANSWER_MS = 4000
/** Taking the file, before the bar starts. */
export const TAKE_MS = 1300
export const FILL_MS = 2400
export const DONE_AT = TAKE_MS + FILL_MS
export const CHOOSE_AT = DONE_AT + 1000
export const MAX_TARGETS = 3
const SLACK = 4

const eOut = (x) => 1 - (1 - x) ** 3
const eIn = (x) => x ** 3
const eInOut = (x) => (x < 0.5 ? 4 * x ** 3 : 1 - (-2 * x + 2) ** 3 / 2)

export function uploadCurve(u) {
  if (u < 0.4) return 0.6 * eOut(u / 0.4)
  if (u < 0.85) return 0.6 + 0.32 * eInOut((u - 0.4) / 0.45)
  return 0.92 + 0.08 * eIn((u - 0.85) / 0.15)
}

/** Where the sequence is, `since` ms after the drop. */
export function sequenceAt(since) {
  const share = Math.max(0, Math.min(1, (since - TAKE_MS) / FILL_MS))
  const progress = share === 1 ? 1 : uploadCurve(share)
  return { progress, tens: Math.floor(share * 10), done: since >= DONE_AT, choose: since >= CHOOSE_AT }
}

/** The chats a file can be dropped straight into: coding Apps that have one. */
export const dropTargets = (slots) => slots.filter((slot) => slot.id.startsWith('app:') && slot.chat && !slot.chat.outside).slice(0, MAX_TARGETS)

export function dropTargetAt({ x, y }, rects) {
  const i = rects.findIndex((r) => x >= r.x - SLACK && x <= r.x + r.w + SLACK && y >= r.y - SLACK && y <= r.y + r.h + SLACK)
  return i < 0 ? null : i
}

/** The shell's refusal codes, in the island's words. */
export const dropError = (code) => ({
  'not-dropped': t('Only files dropped on the island can be added.'),
  folder: t("Folders can't be dropped yet."),
  unreadable: t('That file could not be read.'),
  gone: t('That copy is no longer there. Drop the file again.'),
  'too-large': t('This file is over 10 MB. Choose a smaller one.'),
  unsupported: t("Drop isn't available on this computer."),
}[String(code)] ?? t('That file could not be added.'))
