// Fingers on a terminal: a tap, a scroll that runs on, a pinch for the size of
// the letters, and a hold that selects.

const SLOP = 8
const HOLD_MS = 420
const FRICTION = 0.0032
const FASTEST = 5

/**
 * `on`: `tap(x, y)`, `scroll(dx, dy)`, `pinch(scale, done)`, `hold(x, y)`,
 * `extend(x, y)`, `release()`.
 */
export function listenToFingers(element, on, { frame = requestAnimationFrame, unframe = cancelAnimationFrame, now = () => performance.now(), wait = setTimeout, stop = clearTimeout, calm = () => false } = {}) {
  const fingers = new Map()
  let mode = null
  let timer = null
  let gliding = null
  let apart = 0
  let speed = 0
  let at = 0
  let tapped = null
  const still = () => { if (gliding) unframe(gliding); gliding = null }
  const unhold = () => { if (timer) stop(timer); timer = null }
  const distance = () => { const [a, b] = [...fingers.values()]; return Math.hypot(a.x - b.x, a.y - b.y) }

  const glide = () => {
    let last = now()
    const step = () => {
      const time = now()
      const passed = Math.min(40, time - last)
      last = time
      const slower = Math.max(0, Math.abs(speed) - FRICTION * passed)
      on.scroll(0, Math.sign(speed) * ((Math.abs(speed) + slower) / 2) * passed)
      speed = Math.sign(speed) * slower
      gliding = speed ? frame(step) : null
    }
    gliding = frame(step)
  }
  const down = (event) => {
    if (event.pointerType === 'mouse') return
    const wasGliding = Boolean(gliding)
    still()
    fingers.set(event.pointerId, { x: event.clientX, y: event.clientY })
    element.setPointerCapture?.(event.pointerId)
    if (fingers.size === 2) { unhold(); if (mode === 'select') on.release(); mode = 'pinch'; apart = distance(); return }
    if (fingers.size > 2) return
    // A finger that stops a scroll does nothing else.
    mode = wasGliding ? 'stopped' : 'press'
    speed = 0
    at = now()
    if (mode === 'press') timer = wait(() => { timer = null; if (mode === 'press') { mode = 'select'; on.hold(event.clientX, event.clientY) } }, HOLD_MS)
  }
  const move = (event) => {
    const finger = fingers.get(event.pointerId)
    if (!finger) return
    const [x, y] = [event.clientX, event.clientY]
    if (mode === 'pinch') {
      Object.assign(finger, { x, y })
      if (fingers.size === 2 && apart) on.pinch(distance() / apart, false)
      return
    }
    if (mode === 'select') return on.extend(x, y)
    if (mode === 'press' || mode === 'stopped') {
      if (Math.hypot(x - finger.x, y - finger.y) < SLOP) return
      unhold()
      mode = 'scroll'
      Object.assign(finger, { x, y })
      at = now()
      return
    }
    if (mode !== 'scroll') return
    const time = now()
    const passed = Math.max(1, time - at)
    on.scroll(finger.x - x, finger.y - y)
    speed = speed * 0.6 + ((finger.y - y) / passed) * 0.4
    at = time
    Object.assign(finger, { x, y })
  }
  const up = (event) => {
    if (!fingers.delete(event.pointerId)) return
    unhold()
    if (mode === 'pinch') { on.pinch(null, true); mode = fingers.size ? 'done' : null; return }
    if (fingers.size) return
    const ended = mode
    mode = null
    if (event.type === 'pointercancel') { if (ended === 'select') on.release(); return }
    if (ended === 'press') {
      // An iPhone brings its keyboard only for what happens in `touchend`, which comes next.
      if (event.pointerType === 'touch') tapped = [event.clientX, event.clientY]
      else on.tap(event.clientX, event.clientY)
    }
    if (ended === 'select') on.release()
    if (ended === 'scroll' && now() - at < 60 && Math.abs(speed) > 0.05 && !calm()) {
      speed = Math.max(-FASTEST, Math.min(FASTEST, speed))
      glide()
    }
  }
  const lifted = (event) => {
    // No mouse is made up out of it, which would take the focus somewhere else.
    event.preventDefault()
    const spot = tapped
    tapped = null
    if (spot) on.tap(...spot)
  }
  const menu = (event) => event.preventDefault()
  element.addEventListener('touchend', lifted)
  element.addEventListener('pointerdown', down)
  element.addEventListener('pointermove', move)
  element.addEventListener('pointerup', up)
  element.addEventListener('pointercancel', up)
  element.addEventListener('contextmenu', menu)
  return () => {
    still()
    unhold()
    element.removeEventListener('pointerdown', down)
    element.removeEventListener('pointermove', move)
    element.removeEventListener('pointerup', up)
    element.removeEventListener('pointercancel', up)
    element.removeEventListener('contextmenu', menu)
    element.removeEventListener('touchend', lifted)
  }
}

const URL_AT = /https?:\/\/[^\s"'<>`]+[^\s"'<>`.,:;!?)\]}]/g

/** The text of the whole line a row belongs to, and where the row begins in it. */
function lineAt(buffer, row, cols) {
  let first = row
  while (first > 0 && buffer.getLine(first)?.isWrapped) first -= 1
  let text = ''
  for (let y = first; ; y += 1) {
    const line = buffer.getLine(y)
    if (!line || (y > first && !line.isWrapped)) break
    text += line.translateToString(false, 0, cols)
  }
  return { text, before: (row - first) * cols, first }
}

export function linkAt(buffer, col, row, cols) {
  const { text, before } = lineAt(buffer, row, cols)
  for (const match of text.matchAll(URL_AT)) if (before + col >= match.index && before + col < match.index + match[0].length) return match[0]
  return null
}

/** The word under a finger, as `[row, col, length]`; a path or an address is one word. */
export function wordAt(buffer, col, row, cols) {
  const { text, before, first } = lineAt(buffer, row, cols)
  const at = before + col
  const part = /[^\s"'`()[\]{}<>|;,]/
  if (!part.test(text[at] ?? ' ')) return null
  let start = at
  let end = at + 1
  while (start > 0 && part.test(text[start - 1])) start -= 1
  while (end < text.length && part.test(text[end])) end += 1
  return [first + Math.floor(start / cols), start % cols, end - start]
}
