// A start shorter than this shows no skeleton: see workspace-boot.css.
export const SKELETON_AFTER_MS = 150

// How long the skeleton takes to fade off the finished app.
export const SKELETON_FADE_MS = 220

// When a start has taken long enough that a way out is worth offering.
export const DESKTOP_SLOW_START_MS = 8000

export function startupDelayRemaining(delay, elapsed = globalThis.performance?.now() ?? 0) {
  return Math.max(0, delay - elapsed)
}
