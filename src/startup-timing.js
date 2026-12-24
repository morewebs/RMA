export const DESKTOP_SKELETON_DELAY_MS = 750

// When a start has taken long enough that a way out is worth offering.
export const DESKTOP_SLOW_START_MS = 8000

export function startupDelayRemaining(elapsed = globalThis.performance?.now() ?? 0, delay = DESKTOP_SKELETON_DELAY_MS) {
  return Math.max(0, delay - elapsed)
}
