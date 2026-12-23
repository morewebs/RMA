// The island in a corner of the screen: a tile that opens from its corner, the
// other chats on a quarter circle around the one in front. Pure; CSS pixels, y
// down.

export const PLACEMENTS = ['top', 'top-left', 'top-right', 'bottom-left', 'bottom-right']
export const placement = (raw) => (PLACEMENTS.includes(raw) ? raw : 'top')
export const isCorner = (position) => placement(position) !== 'top'

export const TILE = 60
export const BUBBLE = 40
export const BUBBLE_GAP = 8
export const STAGGER_MS = 60
export const HOME_HEIGHT = 260
/** The room the face in front and its circle take beside the card. */
export const COLUMN = 230
export const ARC_MAX = 5
export const SWAP_MS = 500
export const RING_MS = 240
/** A face picked from the tile's row swaps once the island has opened. */
export const SWAP_WAIT_MS = 420

const RADIUS = 150
const INSET = 50
const PULL = 30
const LIFT = 4
const PAD = 4
const BULGE = 46

const right = (position) => position.endsWith('right')
const bottom = (position) => position.startsWith('bottom')

export const peekWidth = (count) => TILE + count * (BUBBLE + BUBBLE_GAP)

/** Where each small tile goes, inside the row the tile and they make. */
export function bubbleCentres(count, position) {
  return Array.from({ length: count }, (_, i) => {
    const d = BUBBLE_GAP + BUBBLE / 2 + i * (BUBBLE + BUBBLE_GAP)
    return { x: right(position) ? peekWidth(count) - TILE - d : TILE + d, y: TILE / 2 }
  })
}

function arcCentre(position, { w, h }) {
  return { x: right(position) ? w - INSET : INSET, y: (bottom(position) ? h - INSET : INSET) - LIFT }
}

/** The face in front: in the corner, pulled towards its circle. */
export function homeCentre(position, size) {
  const c = arcCentre(position, size)
  return { x: c.x + (right(position) ? -PULL : PULL), y: c.y + (bottom(position) ? -PULL : PULL) }
}

const ARCS = { 'top-left': [0, 90], 'top-right': [180, 90], 'bottom-left': [0, -90], 'bottom-right': [180, 270] }

export function arcPoints(count, position, size) {
  const c = arcCentre(position, size)
  const [from, to] = ARCS[position]
  const step = to > from ? PAD : -PAD
  return Array.from({ length: count }, (_, i) => {
    const t = count === 1 ? 0.5 : i / (count - 1)
    const a = ((from + step + (to - step - from - step) * t) * Math.PI) / 180
    return { x: c.x + RADIUS * Math.cos(a), y: c.y + RADIUS * Math.sin(a) }
  })
}

export const swapEase = (x) => {
  const t = Math.max(0, Math.min(1, x))
  return t < 0.5 ? 4 * t ** 3 : 1 - (-2 * t + 2) ** 3 / 2
}

/** A curve bowed to one side; the same call the other way bows to the other. */
export function swapPoint(t, from, to) {
  if (t <= 0) return from
  if (t >= 1) return to
  const [dx, dy] = [to.x - from.x, to.y - from.y]
  const length = Math.max(1, Math.hypot(dx, dy))
  const control = { x: (from.x + to.x) / 2 - (dy / length) * BULGE, y: (from.y + to.y) / 2 + (dx / length) * BULGE }
  const u = 1 - t
  return {
    x: u * u * from.x + 2 * u * t * control.x + t * t * to.x,
    y: u * u * from.y + 2 * u * t * control.y + t * t * to.y,
  }
}

export const swapOrder = (ids, arriving, leaving) => ids.map((id) => (id === arriving ? leaving : id))
