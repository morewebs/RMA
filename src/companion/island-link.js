// How the companion answers the pointer: eyes that follow, the hover that wins
// a heart, pokes until dizzy, and the glances of a resting companion. Pure but
// for the engine it drives and the timers it is given.

export const GAZE_X = 260
export const GAZE_Y = 200
export const LOVE_AFTER = 1900
export const LOVE_COOLDOWN = 6000
export const REARM_PX = 40
export const HOVER_EYES = 1.08
export const DIZZY_MS = 3300
export const DIZZY_VIEW = 'dizzy'
export const CLOSED_EVERY = [2500, 6000]
export const CLOSED_BLINK = 0.55

/** The cues this file asks for. */
export const POINTER_CUES = ['companion-hover', 'companion-love', 'companion-poke', 'companion-annoyed', 'companion-dizzy']

/** Where the eyes go for a pointer `dx`, `dy` pixels from the companion's centre. */
export function gaze(dx, dy) {
  return { x: Math.tanh(dx / GAZE_X), y: -Math.tanh(dy / GAZE_Y) || 0 }
}

/** Page pointer events, for a window that has no global cursor to poll. */
export function followPageCursor(engine, rect, target = globalThis.window) {
  const move = (event) => {
    const box = rect()
    if (!box) return
    const look = gaze(event.clientX - (box.left + box.width / 2), event.clientY - (box.top + box.height / 2))
    engine.lookAt(look.x, look.y)
  }
  const leave = () => engine.lookAt(0, 0)
  target.addEventListener('pointermove', move, { passive: true })
  target.document?.documentElement.addEventListener('pointerleave', leave)
  return () => {
    target.removeEventListener('pointermove', move)
    target.document?.documentElement.removeEventListener('pointerleave', leave)
    leave()
  }
}

export function createPointerLink({
  engine, cue = () => {}, clock = () => Date.now(), random = Math.random,
  setTimer = (fn, ms) => setTimeout(fn, ms), clearTimer = (id) => clearTimeout(id),
  view = () => 'overview', onView = () => {}, onRestore = () => {}, defaultView = 'overview',
  restState = () => 'idle',
}) {
  let hovering = false
  let override = null
  let lovedAt = Number.NEGATIVE_INFINITY
  let armed = null
  let armedAt = null
  let dizzyTimer = null
  let closedTimer = null
  let previous = null

  const cooled = () => clock() - lovedAt >= LOVE_COOLDOWN
  const disarm = () => {
    if (armed != null) clearTimer(armed)
    armed = null
    armedAt = null
  }
  const arm = (x, y) => {
    disarm()
    armedAt = [x, y]
    armed = setTimer(() => {
      armed = null
      if (!hovering || override || !cooled()) return
      lovedAt = clock()
      engine.triggerEmote('love')
      cue('companion-love')
    }, LOVE_AFTER)
  }

  function hover(x, y) {
    if (override) return
    if (!hovering) {
      hovering = true
      if (!cooled()) return
      engine.blink()
      engine.tgEs = HOVER_EYES
      cue('companion-hover')
      arm(x, y)
    } else if (armed != null && Math.hypot(x - armedAt[0], y - armedAt[1]) > REARM_PX) {
      arm(x, y)
    }
  }

  function leave() {
    hovering = false
    disarm()
    engine.tgEs = 1
    engine.onWake?.()
  }

  function dizzy() {
    if (override) return
    leave()
    override = 'dizzy'
    previous = view()
    engine.setState('dizzy')
    cue('companion-dizzy')
    onView(DIZZY_VIEW)
    dizzyTimer = setTimer(() => {
      dizzyTimer = null
      override = null
      engine.setState(restState())
      onRestore(previous === DIZZY_VIEW ? defaultView : previous)
      engine.triggerEmote('happy')
    }, DIZZY_MS)
  }

  const closedLife = {
    start(folded = () => true) {
      closedLife.stop()
      const [least, most] = CLOSED_EVERY
      const next = () => {
        closedTimer = setTimer(() => {
          if (!folded()) { closedTimer = null; return }
          if (random() < CLOSED_BLINK) engine.blink()
          else engine.lookAt(-0.8 + random() * 1.6, -0.3 + random() * 0.6)
          next()
        }, least + random() * (most - least))
      }
      next()
    },
    stop() {
      if (closedTimer != null) clearTimer(closedTimer)
      closedTimer = null
    },
  }

  engine.onDizzy = dizzy

  return {
    hover,
    leave,
    poke: () => engine.poke(),
    dizzy,
    closedLife,
    get override() { return override },
    dispose() {
      leave()
      closedLife.stop()
      if (dizzyTimer != null) clearTimer(dizzyTimer)
      if (engine.onDizzy === dizzy) engine.onDizzy = null
    },
  }
}
