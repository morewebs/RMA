// The page's half of the phone shell. The other is Kotlin
// (src-tauri/gen/android/.../phone/PhoneShellPlugin.kt), which calls
// `window.__rmaPhone`. It sets the insets by itself; what needs this side is
// the keyboard, which must move the page with it, and the back gesture, which
// moves the surface it is about to close.

import { hasTauri, isMobile } from '../platform.js'
import { motionAllowed } from '../workspace-motion.js'
import { backPreview } from './back-preview.js'
import { notices } from './notices.js'
import { shares } from './shared.js'

// The keyboard moves on while its word reaches the page and the next frame.
const FRAME = 16

/** Sent on the window when `--keyboard-height` changed, before anything is painted. */
export const KEYBOARD_EVENT = 'phone:keyboard'

// What stands on the keyboard, and the edge that says where it stands.
const STANDS = [
  ['.cv-composer', 'top'],
  ['.cv-thread', 'top'],
  ['.nc-headline', 'top'],
  ['[data-phone-sheet]', 'bottom'],
]

/** A sampled curve as CSS. No samples is a straight line. */
export function easingOf(steps) {
  return steps?.length > 1 ? `linear(${steps.join(', ')})` : 'linear'
}

function standing(doc) {
  const found = []
  for (const [selector, edge] of STANDS) {
    for (const node of doc.querySelectorAll(selector)) {
      if (node.closest('[data-leaving]') || !node.getClientRects().length) continue
      found.push({ node, edge, at: node.getBoundingClientRect()[edge] })
    }
  }
  return found
}

/**
 * Keeps the page on top of the keyboard. The layout changes once, to where the
 * keyboard will end, and what stands on it travels there from where it was,
 * with the keyboard's own time and curve. A keyboard under a finger has no
 * end yet, so `move` only shifts.
 */
export function createKeyboard(doc = document, win = window) {
  const root = doc.documentElement
  let height = 0
  let running = []
  let shifted = []

  const settle = () => {
    for (const animation of running) animation.cancel()
    for (const { node } of shifted) node.style.translate = ''
    running = []
    shifted = []
  }

  // The field being typed in stays in sight when the page gets shorter.
  const reveal = () => {
    const field = doc.activeElement
    if (!height || !field?.matches?.('input, textarea, select, [contenteditable="true"]') || field.closest('.cv-composer')) return
    if (field.getBoundingClientRect().bottom > win.innerHeight - height - 16) field.scrollIntoView({ block: 'center' })
  }

  return {
    get height() { return height },
    to(next, duration = 0, steps = [], started = 0) {
      // Read where things are drawn now, which may be mid-way.
      const before = standing(doc)
      settle()
      height = next
      root.style.setProperty('--keyboard-height', `${next}px`)
      win.dispatchEvent(new Event(KEYBOARD_EVENT))
      reveal()
      if (!duration || !motionAllowed()) return
      const late = started ? Math.max(0, Math.min(duration, Date.now() - started + FRAME)) : 0
      for (const { node, edge, at } of before) {
        const by = at - node.getBoundingClientRect()[edge]
        if (Math.abs(by) < 1) continue
        const animation = node.animate([{ translate: `0 ${by}px` }, { translate: '0 0' }], { duration, easing: easingOf(steps) })
        if (late) animation.currentTime = late
        running.push(animation)
      }
    },
    /** Follows a finger: `now` is how much of the keyboard is showing. */
    move(now) {
      if (!shifted.length) {
        for (const animation of running) animation.cancel()
        running = []
        shifted = standing(doc)
      }
      for (const { node } of shifted) node.style.translate = `0 ${height - now}px`
    },
    reveal,
  }
}

/** Joins the page to the phone shell. Does nothing anywhere else. */
export function installPhoneShell(doc = document, win = window) {
  if (!hasTauri || !isMobile) return
  const keyboard = createKeyboard(doc, win)
  win.__rmaPhone = {
    keyboard: keyboard.to,
    keyboardMove: keyboard.move,
    backStart: backPreview.start,
    backMove: backPreview.move,
    backCancel: backPreview.cancel,
    backDone: backPreview.done,
    shared: shares.collect,
    pressed: notices.collect,
  }
  // What was shared can also be what started the app.
  shares.collect()
  doc.addEventListener('focusin', () => win.requestAnimationFrame(keyboard.reveal))

  const root = doc.documentElement
  const theme = () => {
    import('@tauri-apps/api/core')
      .then(({ invoke }) => invoke('phone_theme', { dark: root.dataset.theme !== 'light' }))
      .catch(() => {})
  }
  // The first call also asks for the insets and the keyboard as they are now.
  theme()
  new MutationObserver(theme).observe(root, { attributes: true, attributeFilter: ['data-theme'] })
}
