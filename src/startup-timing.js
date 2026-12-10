export const DESKTOP_SKELETON_DELAY_MS = 750

export function startupDelayRemaining(elapsed = globalThis.performance?.now() ?? 0) {
  return Math.max(0, DESKTOP_SKELETON_DELAY_MS - elapsed)
}
