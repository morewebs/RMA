// The rules behind What's new: whether this launch shows it, what "so far"
// adds up to, and which glyph an item names. Pure; whats-new.json holds the
// words, controller.js the timing.

import { mergedSeconds } from '../recap-summary.js'

export const SEEN_KEY = 'openremote-whats-new-seen'
export const MAX_ITEMS = 4
export const MAX_TITLE = 48
export const MAX_DETAIL = 110

// The names whats-new.json may use, each with its Phosphor glyph.
export const ICONS = Object.freeze({
  update: 'ArrowsClockwise',
  languages: 'Translate',
  terminal: 'TerminalWindow',
  checklist: 'ListChecks',
  bell: 'Bell',
  chat: 'ChatCircle',
  mic: 'Microphone',
  phone: 'DeviceMobile',
  shield: 'ShieldCheck',
  sparkles: 'Sparkle',
  bolt: 'Lightning',
  puzzle: 'PuzzlePiece',
  paint: 'PaintBrush',
  eye: 'Eye',
  keyboard: 'Keyboard',
  heart: 'Heart',
  clock: 'Clock',
  download: 'DownloadSimple',
  bug: 'Bug',
})

export const iconName = (name) => (Object.hasOwn(ICONS, name) ? name : 'sparkles')

/** A `{ en, fr, ... }` map in the given language, else in English. */
export const localized = (words, lang) => words?.[lang] || words?.en || ''

export const entryFor = (releases, version) => releases.find((each) => each.version === version) ?? null

export function compareVersions(a, b) {
  const parts = (value) => String(value).split(/[.+-]/).slice(0, 4).map((part) => Number.parseInt(part, 10) || 0)
  const left = parts(a)
  const right = parts(b)
  for (let i = 0; i < 4; i += 1) {
    const difference = (left[i] ?? 0) - (right[i] ?? 0)
    if (difference) return Math.sign(difference)
  }
  return 0
}

/**
 * `record` is whether to remember `current` now. A release that is to be shown
 * is remembered only once it has been on screen.
 */
export function decideOnLaunch({ lastSeen, current, hasEntry, usedBefore }) {
  if (!lastSeen) {
    const show = Boolean(usedBefore && hasEntry)
    return { show, record: !show }
  }
  const order = compareVersions(current, lastSeen)
  if (order === 0) return { show: false, record: false }
  const show = order > 0 && Boolean(hasEntry)
  return { show, record: !show }
}

/** Whether there is any sign this computer ran RMA before this launch. */
export function usedBefore({ consent = null, onboarded = false, turns = 0, decisions = 0, dictations = 0, notes = 0 } = {}) {
  return consent != null || onboarded || [turns, decisions, dictations, notes].some((count) => count > 0)
}

const ANSWERED = new Set(['allow', 'always', 'deny'])

/**
 * The totals shown on the second step, in their fixed order, zeros left out.
 * `words`, `minutesSaved` and `calls` stay zero until something counts them.
 */
export function soFar({ turns = [], decisions = [], words = 0, minutesSaved = 0, calls = 0 } = {}) {
  return [
    ['sessions', turns.length],
    ['time', Math.floor(mergedSeconds(turns) / 60)],
    ['lines', turns.reduce((sum, turn) => sum + (Number(turn.lines_added) || 0), 0)],
    ['decisions', decisions.filter((each) => ANSWERED.has(each.decision)).length],
    ['words', words],
    ['saved', minutesSaved],
    ['calls', calls],
  ].filter(([, value]) => value > 0).map(([id, value]) => ({ id, value }))
}

export const releasePage = (version) => `https://github.com/morewebs/RMA/releases/tag/v${version}`
