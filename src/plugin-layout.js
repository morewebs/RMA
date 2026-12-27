// What a plugin's page is told about where it stands: on a phone or not, how
// much of the frame the system bars and the keyboard cover, and the size of
// ordinary text. Free of React, so the sums are tested directly.

const PHONE_TEXT = 16
const DESKTOP_TEXT = 13

const NOTHING = { top: 0, right: 0, bottom: 0, left: 0 }
const px = (value) => Math.max(0, Math.round(value) || 0)

/**
 * `frame` and `screen` are rects, `safe` the system's insets and `keyboard`
 * its height, all in CSS pixels. Only what truly lies over the frame counts:
 * a frame that already ends above the home bar is told 0.
 */
export function frameLayout({ phone, frame, screen, safe = NOTHING, keyboard = 0 }) {
  const textSize = phone ? PHONE_TEXT : DESKTOP_TEXT
  if (!phone || !frame || !screen || !frame.width || !frame.height) return { phone: Boolean(phone), safeArea: { ...NOTHING }, keyboard: 0, textSize }
  const under = screen.bottom - frame.bottom
  return {
    phone: true,
    safeArea: {
      top: px(safe.top - (frame.top - screen.top)),
      right: px(safe.right - (screen.right - frame.right)),
      bottom: px(safe.bottom - under),
      left: px(safe.left - (frame.left - screen.left)),
    },
    keyboard: px(keyboard - under),
    textSize,
  }
}

/** Reads a frame's layout off the page. The drawer moves the whole sheet, so
    the frame is measured against the sheet and not against the window. */
export function measureLayout(el, phone, win = window) {
  if (!phone || !el?.isConnected) return frameLayout({ phone })
  const style = win.getComputedStyle(win.document.documentElement)
  const read = (name) => Number.parseFloat(style.getPropertyValue(name)) || 0
  const sheet = el.closest('.app-sheet')
  return frameLayout({
    phone,
    frame: el.getBoundingClientRect(),
    screen: sheet ? sheet.getBoundingClientRect() : { top: 0, left: 0, right: win.innerWidth, bottom: win.innerHeight },
    safe: { top: read('--safe-top'), right: read('--safe-right'), bottom: read('--safe-bottom'), left: read('--safe-left') },
    keyboard: read('--keyboard-height'),
  })
}

export const sameLayout = (a, b) =>
  Boolean(a && b) &&
  a.phone === b.phone &&
  a.keyboard === b.keyboard &&
  a.textSize === b.textSize &&
  Object.keys(NOTHING).every((side) => a.safeArea[side] === b.safeArea[side])
