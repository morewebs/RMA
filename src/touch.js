// What a finger needs that a mouse does not.

import { hasTauri, isMobile } from './platform.js'

const isFinger = (pointerType) => pointerType === 'touch' || pointerType === 'pen'

let lastPointer = ''
if (typeof document !== 'undefined') {
  document.addEventListener('pointerdown', (e) => { lastPointer = e.pointerType }, true)
}

/** Whether the latest press was a finger or a stylus. */
export const pressedByTouch = () => isFinger(lastPointer)

/**
 * A long-press belongs to the system, which starts its own text selection from
 * it: on the web and in the phone apps the console must leave it alone. The
 * desktop app keeps its menu, since its webview has the engine's turned off.
 * The keyboard's menu key has no pointer type.
 */
export function keepsNativeTextMenu(e, where = { native: hasTauri, mobile: isMobile }) {
  if (where.native && !where.mobile) return false
  return isFinger(e.pointerType ?? lastPointer)
}

/**
 * Whether a window resize should close an open menu. Under a finger, a change
 * of height alone is the soft keyboard sliding away as the menu takes focus.
 */
export function dismissesOnResize({ touch, openWidth, width }) {
  return !touch || width !== openWidth
}
