// The companion's colours. State colours come from the tokens in base.css, read
// live so the stylesheet stays the source; the fallback table answers under
// node --test and before the styles load. The mark's own colours come from
// brand-mark.js.

import { MARK_COLORS } from '../brand-mark.js'

export const FALLBACK = Object.freeze({
  '--accent': '#8ebfff',
  '--attention': '#f2ba65',
  '--red': '#ff8585',
  '--green': '#65cf9c',
  '--dot-idle': '#606060',
  '--surface-raised': '#292929',
  '--surface-canvas': '#191919',
  '--line-control': 'rgba(255, 255, 255, 0.14)',
  '--text-primary': '#f2f2f2',
})

/** Each state's colour: a token, or one of the mark's. Idle keeps all five. */
export const STATE_COLORS = Object.freeze({
  idle: null,
  running: '--accent',
  thinking: MARK_COLORS.magenta,
  searching: MARK_COLORS.blue,
  approval: '--attention',
  question: MARK_COLORS.cyan,
  failed: '--red',
  finished: '--green',
  limited: MARK_COLORS.orange,
  asleep: '--dot-idle',
  dizzy: MARK_COLORS.yellow,
  update: '--accent',
})

/** The halo's strength: faint at rest, none while dizzy. */
export function glowAlpha(state) {
  if (state === 'idle' || state === 'asleep') return 0.15
  return state === 'dizzy' ? 0 : 0.65
}

export function parseColor(value) {
  const text = String(value ?? '').trim()
  const hex = /^#([0-9a-f]{3,8})$/i.exec(text)?.[1]
  if (hex) {
    const full = hex.length <= 4 ? [...hex].map((c) => c + c).join('') : hex
    return [0, 2, 4].map((i) => Number.parseInt(full.slice(i, i + 2), 16))
  }
  const rgb = /^rgba?\(\s*([\d.]+)[ ,]+([\d.]+)[ ,]+([\d.]+)/i.exec(text)
  return rgb ? [Number(rgb[1]), Number(rgb[2]), Number(rgb[3])] : [173, 173, 173]
}

export const rgba = (color, alpha = 1) => `rgba(${color.map(Math.round).join(',')},${alpha})`
export const mixColor = (a, b, t) => a.map((v, i) => v + (b[i] - v) * t)

/** `read(token)` answers a token's value, or an empty string. */
export function createPalette(read = null) {
  const token = (name) => read?.(name)?.trim() || FALLBACK[name]
  const state = (id) => {
    const name = STATE_COLORS[id]
    if (!name) return null
    return parseColor(name.startsWith('--') ? token(name) : name)
  }
  return {
    state,
    core: token('--surface-raised'),
    rim: token('--line-control'),
    canvas: token('--surface-canvas'),
    ink: token('--text-primary'),
  }
}

export function livePalette(doc = globalThis.document) {
  if (!doc || typeof getComputedStyle !== 'function') return createPalette()
  const style = getComputedStyle(doc.documentElement)
  return createPalette((name) => style.getPropertyValue(name))
}
