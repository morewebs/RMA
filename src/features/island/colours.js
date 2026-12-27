// The colour each slot's face and dot wear in the island: ten that read on its
// dark surfaces with the face's dark eyes. Only changes are stored.

import { botFace } from '../../bot-faces.js'

export const ISLAND_PALETTE = [
  '#F2F2F2', '#FF8585', '#FF9D00', '#F2BA65', '#65CF9C',
  '#00AE99', '#8EBFFF', '#3685F5', '#A674F2', '#F02B85',
]

const APP_COLOURS = {
  claude: '#FF9D00', codex: '#8EBFFF', grok: '#F2F2F2', pi: '#65CF9C',
  opencode: '#A674F2', agy: '#3685F5', kilo: '#F2BA65', muse: '#00AE99',
}

export function normalizeHex(value) {
  const match = typeof value === 'string' ? /^#?([0-9a-f]{6})$/i.exec(value.trim()) : null
  return match ? `#${match[1].toUpperCase()}` : null
}

/** Stored colours, bad entries dropped. Ids this build does not know are kept. */
export function parseSlotColours(raw) {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return {}
  return Object.fromEntries(Object.entries(raw).flatMap(([id, value]) => {
    const hex = normalizeHex(value)
    return hex ? [[id, hex]] : []
  }))
}

export function defaultColour(slotId, avatar) {
  const [kind, key = ''] = String(slotId).split(/:(.*)/s)
  if (kind === 'app' && APP_COLOURS[key]) return APP_COLOURS[key]
  return botFace(key, avatar).color.toUpperCase()
}

export const slotColour = (slotId, stored, avatar) =>
  normalizeHex(stored?.[slotId]) ?? defaultColour(slotId, avatar)

/** Picking the default colour, or nothing, clears the entry. */
export function withSlotColour(stored, slotId, value, avatar) {
  const next = { ...stored }
  const hex = normalizeHex(value)
  if (!hex || hex === defaultColour(slotId, avatar)) delete next[slotId]
  else next[slotId] = hex
  return next
}
