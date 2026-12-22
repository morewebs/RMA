// The companion on the desktop: the numbers and the pure decisions. No window
// is made yet; the shell that owns one will drive these.
//
// The desktop geometry and life cycle are adapted from MIT-licensed code, see
// THIRD-PARTY_NOTICES.md.

import { gaze } from './island-link.js'

export const PANEL_SIZE = 120
/** The companion's canvas inside that window. */
export const DRAW_SIZE = 96
/** Seconds without agent activity before it may fall asleep. */
export const SLEEP_TIMEOUT = 120
/** It only dozes off once the pointer is at least this far away. */
export const SLEEP_DISTANCE = 150
export const BODY_RADIUS_FRACTION = 0.24
export const RETRACT_DELAY_MS = 450
export const RETURN_DELAY_MS = 600
export const DOUBLE_CLICK_MS = 300
export const DRAG_THRESHOLD = 3
export const POINTER_MEMORY_MS = 4000
export const AWAKE_FPS = 30
export const ASLEEP_FRAME_MS = 250

/** `quiet` puts it to sleep at once; a drag keeps it awake. */
export function shouldSleep({ sinceActive, distance, dragging = false, quiet = false }) {
  if (dragging) return false
  return quiet || (sinceActive > SLEEP_TIMEOUT && distance >= SLEEP_DISTANCE)
}

/** What counts as agent activity: any state but idle or asleep, or dancing outside quiet. */
export function agentActive(state, { dancing = false, quiet = false } = {}) {
  return (state !== 'idle' && state !== 'asleep') || (dancing && !quiet)
}

/** The round body inside the square window, in window coordinates. */
export function isOverBody(x, y, size = PANEL_SIZE) {
  return Math.hypot(x - size / 2, y - size / 2) <= size * BODY_RADIUS_FRACTION
}

export const lookAt = (origin, cursor) => gaze(cursor.x - origin.x, cursor.y - origin.y)

/** With a cursor poll the distance is measured; without one, the pointer is near while it was just over. */
export function pointerDistance({ poll, cursor = null, sincePointerMs = Number.POSITIVE_INFINITY, size = PANEL_SIZE }) {
  if (poll) return cursor ? Math.hypot(cursor.x - size / 2, cursor.y - size / 2) : Number.POSITIVE_INFINITY
  return sincePointerMs < POINTER_MEMORY_MS ? 0 : Number.POSITIVE_INFINITY
}

/** A drag on a surface stretched over the display, which reads display coordinates once applied. */
export function layerDragTopLeft(origin, client, grab, applied) {
  const base = applied ? { x: 0, y: 0 } : origin
  return { x: base.x + client.x - grab.x, y: base.y + client.y - grab.y }
}

/** A drag of a real window: screen coordinates are global, the window moves in physical pixels. */
export function windowDragTopLeft(origin, screen, screenAtPress, dpr) {
  return { x: origin.x + (screen.x - screenAtPress.x) * dpr, y: origin.y + (screen.y - screenAtPress.y) * dpr }
}
