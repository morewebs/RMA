// The island's sizes, in logical pixels, inside a fixed panel window that the
// shape hangs from at the top centre.

import { HOME_HEIGHT, TILE, isCorner, peekWidth } from './corner.js'

export const PANEL = Object.freeze({ w: 720, h: 320 })
export const COMPACT = Object.freeze({ w: 288, h: 32 })
export const OPEN = Object.freeze({ w: 640, h: 160 })
export const FOLDED = Object.freeze({ w: 80, h: 24 })
/** The invisible strip that wakes an island that shows nothing when folded. */
export const STRIP = Object.freeze({ w: 240, h: 6 })
/** How far outside the shape the pointer still counts as on it. */
export const HIT_MARGIN = 14
export const COUNTDOWN_WIDTH = 160
/** The window shrinks once the fold has been seen to finish. */
export const SHRINK_MS = 420

/** A folded window that is already small grows at once, or its new words are cut off. */
export const shrinkDelay = (shrunk, from, to) => (shrunk && (to.w > from.w || to.h > from.h) ? 0 : SHRINK_MS)

export function targetSize(state, { wake = false, foldedWidth = FOLDED.w, view, picker = false, clock = false, gauge = false, menu = false, position, bubbles = 0 } = {}) {
  if (isCorner(position)) {
    if (state === 'folded') return { w: TILE, h: TILE }
    if (state === 'compact') return { w: peekWidth(bubbles), h: TILE }
    if (view === 'overview' || view === 'empty') return { w: OPEN.w, h: HOME_HEIGHT }
  }
  if (state === 'folded') return wake ? STRIP : { w: foldedWidth, h: FOLDED.h }
  // The clock and the usage gauge together need room of their own.
  if (state === 'compact') return clock && gauge ? { w: COMPACT.w + 64, h: COMPACT.h } : COMPACT
  // A dropdown has to fit inside the shape, which is what takes the mouse.
  if (menu) return { w: OPEN.w, h: PANEL.h - 20 }
  if (view === 'drop') return { w: OPEN.w, h: 176 }
  if (view === 'email') return { w: OPEN.w, h: 200 }
  if (view === 'changes') return { w: OPEN.w, h: PANEL.h - 20 }
  // A card with options to pick from needs the extra room.
  return view === 'request' && picker ? { w: OPEN.w, h: 200 } : OPEN
}

/**
 * How tall the card inside is. A bottom corner grows upward, so there a menu's
 * room is added above the card and nothing on it moves.
 */
export function contentHeight(state, flags) {
  const held = flags?.menu && isCorner(flags.position) && flags.position.startsWith('bottom')
  return targetSize(state, held ? { ...flags, menu: false } : flags).h
}

export function shapeRect(state, flags) {
  const { w, h } = targetSize(state, flags)
  // In a corner the shape holds on to the panel's own corner.
  const corner = isCorner(flags?.position) ? flags.position : null
  const x = !corner ? (PANEL.w - w) / 2 : corner.endsWith('right') ? PANEL.w - w : 0
  return { x, y: corner?.startsWith('bottom') ? PANEL.h - h : 0, w, h }
}

export const shouldPushRect = (prev, next) =>
  !prev || ['x', 'y', 'w', 'h'].some((side) => Math.abs(prev[side] - next[side]) > 0.5)

export function insideShape(point, rect) {
  return point.x >= rect.x - HIT_MARGIN && point.x <= rect.x + rect.w + HIT_MARGIN
    && point.y >= rect.y - HIT_MARGIN && point.y <= rect.y + rect.h + HIT_MARGIN
}

/** What is left of the countdown line, 1 to 0, or null while it does not show. */
export function countdownFraction(now, dueAt, delaySeconds) {
  if (dueAt == null) return null
  const span = Math.min(10, delaySeconds * 0.6)
  const left = (dueAt - now) / 1000
  if (!(left < span)) return null
  return Math.max(0, left / span)
}

const whole = (value, fallback) => (Number.isFinite(Number(value)) && Number(value) !== 0 ? Math.trunc(Number(value)) : fallback)

export const clampAutoFold = (value) => Math.max(5, Math.min(120, whole(value, 15)))
export const clampFoldAway = (value) => Math.max(1, Math.min(1440, whole(value, 3)))
