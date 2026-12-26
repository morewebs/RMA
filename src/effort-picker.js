import { consoleError } from './error-copy.js'

// The App's spelling is also the display label, including short names such as xhigh.
export function effortLabel(tier) {
  return tier || 'Default effort'
}

/**
 * What the effort panel says for a tier index. -1 is a chat that leaves
 * effort to the App: it has no tier, so the panel must not name the first.
 */
export function effortPanelLabel(tiers, index) {
  return index >= 0 && tiers?.[index] != null ? effortLabel(tiers[index]) : 'App default'
}

/**
 * The tier to commit when the slider lands on `index`, or null. `chosen` is
 * the chat's own tier index, -1 when unset, so the first tier is a choice
 * like any other rather than a match for a value that was never set.
 */
export function effortChoice(tiers, index, chosen) {
  return index !== chosen && tiers?.[index] != null ? tiers[index] : null
}

/**
 * Map a normalized horizontal ratio (0..1) along the slider track to a clamped
 * tier index (`0..total - 1`).
 */
export function effortIndexFromRatio(ratio, total) {
  if (!total || total < 2) return 0
  const clamped = Math.min(1, Math.max(0, Number(ratio) || 0))
  return Math.min(total - 1, Math.max(0, Math.round(clamped * (total - 1))))
}

/**
 * Resolve keyboard arrow/Home/End navigation across the effort slider.
 * Returns the next index, or `null` if the key does not navigate.
 */
export function nextEffortIndex(currentIndex, key, total) {
  if (!total || total < 1) return null
  const last = total - 1
  // Unset (-1) sits before the first stop: any step lands on it.
  if (!(currentIndex >= 0 && currentIndex <= last)) {
    if (key === 'End') return last
    return ['ArrowRight', 'ArrowDown', 'ArrowLeft', 'ArrowUp', 'Home'].includes(key) ? 0 : null
  }
  const current = currentIndex
  switch (key) {
    case 'ArrowRight':
    case 'ArrowDown':
      return Math.min(last, current + 1)
    case 'ArrowLeft':
    case 'ArrowUp':
      return Math.max(0, current - 1)
    case 'Home':
      return 0
    case 'End':
      return last
    default:
      return null
  }
}

/// The effort a typed `/effort` names, or the reason it cannot be set. A model
/// the App chooses itself has none that RMA knows of.
export function typedEffort(word, tiers, model = null) {
  if (!tiers?.length) throw consoleError(`${model ?? 'This model'} has no effort to set. Pick another model first.`)
  if (!word) throw consoleError(`Say which effort: ${tiers.map((each) => `/effort ${each}`).join(', ')}.`)
  const tier = tiers.find((each) => each.toLowerCase() === word.toLowerCase())
  if (!tier) throw consoleError(`${model ?? 'This model'} has no effort called ${word}.`)
  return tier
}
