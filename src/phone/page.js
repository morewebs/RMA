import { haptic } from '../haptics.js'
import { createDrag } from './drag.js'
import { SPRINGS, resist, restFor } from './spring.js'
import { createSurface } from './surface.js'

const DIM = 0.12
const PARALLAX = 28

// What the page slides over: the page under it, or else the app itself.
function behind(panel) {
  const pages = [...document.querySelectorAll('[data-phone-page]')].filter((page) => page !== panel && !page.closest('[data-leaving]'))
  const under = pages.at(-1) ?? document.querySelector('.app-frame')
  return under && !under.contains(panel) ? under : null
}

/**
 * Makes `panel` a page that slides in from the right over the one before it,
 * and goes back under a finger. Answers `{ depart, detach }`.
 */
export function attachPage(panel, close) {
  const under = behind(panel)
  const surface = createSurface({
    panel,
    close,
    physics: SPRINGS.page,
    mark: 'phonePage',
    scrimClass: 'php-scrim',
    paint: (page, scrim) => (value) => [
      [page, { transform: `translate3d(${(1 - value) * 100}%, 0, 0)` }],
      [scrim, { opacity: String(Math.max(0, Math.min(1, value)) * DIM) }],
      [under, { transform: value > 0 ? `translate3d(${value * -PARALLAX}%, 0, 0)` : 'none' }],
    ],
    // Under a page at rest the one before it is out of sight, so it goes
    // home: a transform would hold every fixed thing inside it.
    onRest: () => { if (under) under.style.transform = '' },
  })
  const { mover, scrim } = surface
  scrim.style.zIndex = getComputedStyle(panel).zIndex
  let from = 1
  let side = 1
  let width = 1

  const drag = createDrag({
    may: () => !surface.gone,
    start(delta) {
      if (delta < 0 && !mover.moving) return false
      width = panel.offsetWidth || 1
      from = mover.grab()
      side = 1
      surface.hold(true)
      return true
    },
    move(distance) {
      const at = resist(from - distance / width, 0, 1, 0)
      const now = at >= 0.5 ? 1 : 0
      if (now !== side) haptic('tick')
      side = now
      mover.set(at)
    },
    end({ velocity, cancelled }) {
      surface.hold(false)
      const speed = cancelled ? 0 : -velocity / width
      if (cancelled || restFor([0, 1], mover.value, speed, width)) mover.to(1, speed)
      else surface.ask(speed)
    },
  })
  const listeners = {
    pointerdown: drag.onPointerDown,
    pointermove: drag.onPointerMove,
    pointerup: drag.onPointerUp,
    pointercancel: drag.onPointerCancel,
    lostpointercapture: drag.onLostPointerCapture,
  }
  for (const [type, listener] of Object.entries(listeners)) panel.addEventListener(type, listener)

  return {
    depart: surface.depart,
    detach() {
      for (const [type, listener] of Object.entries(listeners)) panel.removeEventListener(type, listener)
      surface.detach()
    },
  }
}
