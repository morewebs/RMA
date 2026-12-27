import { isMobile, hasTauri } from './platform.js'

// Small taps the hand feels, for moments the person causes or waits for:
// `tick` a commit point or a picker value, `confirm` a message sent,
// `success` a reply finished, `warning` an approval or a destructive step.
// Never on scrolling or on text as it streams.
export const HAPTICS = ['tick', 'confirm', 'success', 'warning']

/** Silent wherever the platform has none; the system's own switch decides the rest. */
export function haptic(kind) {
  if (!hasTauri || !isMobile || !HAPTICS.includes(kind)) return
  import('@tauri-apps/api/core').then(({ invoke }) => invoke('phone_haptic', { kind })).catch(() => {})
}
