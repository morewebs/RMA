// One loop for every ambient canvas (the Studio, the living headers). Slow
// drifts look the same at 30 frames a second, 10 are plenty behind other
// windows, and nothing at all is drawn while nothing can be seen.
//
// The pacing rules are adapted from MIT-licensed code, see
// THIRD-PARTY_NOTICES.md.

export const FPS_FOCUSED = 30
export const FPS_BACKGROUND = 10
export const MAX_DT = 0.12
const STARVED_MS = 250
const STARVED_EVERY_MS = 33

export const shouldAnimate = (live, visibility, windowShown) => live > 0 && windowShown && visibility === 'visible'
export const frameInterval = (focused) => 1000 / (focused ? FPS_FOCUSED : FPS_BACKGROUND)
/** A quarter of a 60 Hz frame of slack, so a 60 Hz screen draws every other frame. */
export const frameDue = (now, last, interval) => now - last >= interval - 4
/** Whether a box shows at least one pixel of a width x height viewport. */
export const onScreen = (box, width, height) =>
  box.width > 0 && box.height > 0 && box.bottom > 0 && box.right > 0 && box.top < height && box.left < width

function browserHost() {
  return {
    visibility: () => document.visibilityState,
    focused: () => document.hasFocus(),
    viewport: () => [window.innerWidth, window.innerHeight],
    now: () => performance.now(),
    raf: (fn) => requestAnimationFrame(fn),
    cancelRaf: (id) => cancelAnimationFrame(id),
    setTimer: (fn, ms) => setTimeout(fn, ms),
    clearTimer: (id) => clearTimeout(id),
    watch(fn) {
      const events = [[document, 'visibilitychange'], [window, 'focus'], [window, 'blur'], [document, 'scroll'], [window, 'resize']]
      for (const [target, name] of events) target.addEventListener(name, fn, { capture: true, passive: true })
      return () => {
        for (const [target, name] of events) target.removeEventListener(name, fn, { capture: true })
      }
    },
  }
}

export function createAmbientLoop(host = browserHost()) {
  const items = new Set()
  let frame = null
  let timer = null
  let starved = false
  let unwatch = null

  const cancel = () => {
    if (frame != null) host.cancelRaf(frame)
    if (timer != null) host.clearTimer(timer)
    frame = null
    timer = null
  }

  const seen = (item) => {
    const box = item.element?.getBoundingClientRect()
    return !box || onScreen(box, ...host.viewport())
  }

  // A still item (reduced motion) draws once when it asks, then rests.
  const wants = (item) => (!item.still?.() || item.dirty) && seen(item)

  function ask() {
    if (frame != null || !shouldAnimate([...items].filter(wants).length, host.visibility(), true)) return
    frame = host.raf(() => { starved = false; tick() })
    // Some windows stop handing out frames while still on screen.
    timer = host.setTimer(() => { starved = true; tick() }, starved ? STARVED_EVERY_MS : STARVED_MS)
  }

  function tick() {
    cancel()
    const now = host.now()
    const interval = frameInterval(host.focused())
    for (const item of items) {
      if (!wants(item)) { item.last = null; continue }
      if (item.last != null && !item.dirty && !frameDue(now, item.last, interval)) continue
      const dt = item.last == null ? 1 / FPS_FOCUSED : Math.min(MAX_DT, (now - item.last) / 1000)
      item.last = now
      item.dirty = false
      item.draw(dt)
    }
    ask()
  }

  return {
    /** `item`: { element, draw(dt), still?() }. Answers { wake, remove }. */
    add(item) {
      item.last = null
      item.dirty = true
      items.add(item)
      unwatch ??= host.watch(() => ask())
      ask()
      return {
        wake() {
          item.dirty = true
          ask()
        },
        remove() {
          items.delete(item)
          if (items.size) return
          cancel()
          unwatch?.()
          unwatch = null
        },
      }
    },
  }
}

let shared = null
export function ambientLoop() {
  shared ??= createAmbientLoop()
  return shared
}
