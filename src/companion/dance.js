// Dancing to music: the bounce itself, and when the companion does it.

export const BPM = 112
export const DANCE_IN = 0.3
export const DANCE_OUT = 0.5

/** The dance fades in over 0.3 s and out over 0.5 s. */
export function stepDanceLevel(level, dancing, dt) {
  const target = dancing ? 1 : 0
  if (level < target) return Math.min(target, level + dt / DANCE_IN)
  if (level > target) return Math.max(target, level - dt / DANCE_OUT)
  return level
}

/**
 * The bounce at `seconds`, for a body of radius R and a dance `level` (0 to 1):
 * a sideways sway, a hop, a tilt, and a squash on landing. It pivots at the
 * bottom of the body.
 */
export function danceTransform(seconds, level, R) {
  const beat = (seconds * BPM) / 60
  const hop = Math.abs(Math.sin(Math.PI * beat))
  const land = Math.pow(1 - hop, 6)
  return {
    dx: 0.08 * R * Math.sin(Math.PI * beat) * level,
    dy: -0.2 * R * hop * level,
    rotate: 0.1 * Math.sin(Math.PI * beat) * level,
    sx: 1 + 0.045 * land * level,
    sy: 1 - 0.06 * land * level,
  }
}

export const DANCE_STATES = new Set(['idle', 'running', 'thinking', 'searching', 'finished'])

/**
 * In the island: whenever music plays while it is compact; open, only on the
 * overview with the music glance in front.
 */
export function islandDances({ playing, compact, view, glanceInFront }) {
  if (!playing) return false
  return compact || (view === 'overview' && glanceInFront === true)
}

/** On the desktop: music plays and the state is one that dances. */
export function desktopDances({ playing, state }) {
  return Boolean(playing) && DANCE_STATES.has(state)
}
