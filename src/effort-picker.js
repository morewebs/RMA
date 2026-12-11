// The App's spelling is also the display label, including short names such as xhigh.
export function effortLabel(tier) {
  return tier || 'Effort'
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
  const current = currentIndex >= 0 && currentIndex <= last ? currentIndex : 0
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
