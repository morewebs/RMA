import { useLayoutEffect, useRef } from 'react'
import { haptic } from '../haptics.js'
import { motionAllowed } from '../workspace-motion.js'
import { SPRINGS, createSpeedometer, resist, restFor } from './spring.js'
import { createSurface } from './surface.js'

const DIM = 0.45
// A finger that moved this far is dragging; under it, it may still be a tap.
const SLOP = 3
// How far the sheet's own colour reaches below it (sheet.css), which is as
// much as it may sit above its place.
const UNDER = 80
// Things inside a sheet that use an up and down drag themselves.
const KEEPS_DRAG = 'input[type="range"], [role="slider"], [data-sheet-ignore]'

/** Whether pulling down at `target` belongs to a list that is not at its top. */
export function scrolledInside(target, panel) {
  for (let el = target; el; el = el.parentElement) {
    if (el.scrollTop > 0 && el.scrollHeight > el.clientHeight + 1) return true
    if (el === panel) return false
  }
  return false
}

const paint = (panel, scrim) => (value) => [
  [panel, { transform: `translate3d(0, ${(1 - value) * 100}%, 0)` }],
  [scrim, { opacity: String(Math.max(0, Math.min(1, value)) * DIM) }],
]

/**
 * Makes `panel` a sheet at the bottom of the phone: it rises, follows a finger
 * and leaves with its speed. Answers `{ depart, detach }`.
 */
export function attachSheet(panel, close) {
  const surface = createSurface({ panel, close, paint, physics: SPRINGS.sheet, mark: 'phoneSheet', scrimClass: 'phs-scrim' })
  const { mover, scrim } = surface
  // A list that filters shorter while someone types must not move the field.
  const steady = panel.querySelector('.nc-search')
  if (steady) panel.style.minHeight = `${panel.offsetHeight}px`

  let drag = null
  const onScrim = (event) => {
    event.stopPropagation()
    surface.ask()
  }

  const down = (event) => {
    if (surface.gone || event.touches.length > 1 || event.target.closest(KEEPS_DRAG)) return
    const touch = event.touches[0]
    const caught = mover.moving
    drag = {
      id: touch.identifier, x: touch.clientX, y: touch.clientY, target: event.target,
      claimed: caught, from: caught ? mover.grab() : 1,
      height: panel.offsetHeight, side: 1, speed: createSpeedometer(),
    }
    surface.hold(caught)
    drag.speed.add(event.timeStamp, touch.clientY)
  }
  // Touch events, not pointer events: only these can keep the browser from
  // starting its own scroll once the drag turns out to be the sheet's.
  const move = (event) => {
    const touch = drag && [...event.changedTouches].find((one) => one.identifier === drag.id)
    if (!touch) return
    const dx = touch.clientX - drag.x
    const dy = touch.clientY - drag.y
    drag.speed.add(event.timeStamp, touch.clientY)
    if (!drag.claimed) {
      if (Math.max(Math.abs(dx), Math.abs(dy)) < SLOP) return
      if (!event.cancelable || dy <= Math.abs(dx) || scrolledInside(drag.target, panel)) {
        drag = null
        return
      }
      drag.claimed = true
      drag.y = touch.clientY
      surface.hold(true)
    }
    if (event.cancelable) event.preventDefault()
    const at = resist(drag.from - (touch.clientY - drag.y) / drag.height, 0, 1, 0.12)
    const side = at >= 0.5 ? 1 : 0
    if (side !== drag.side) haptic('tick')
    drag.side = side
    mover.set(Math.min(at, 1 + UNDER / drag.height))
  }
  const up = (event) => {
    const done = drag
    if (!done || ![...event.changedTouches].some((one) => one.identifier === done.id)) return
    drag = null
    surface.hold(false)
    if (!done.claimed) return
    const cancelled = event.type === 'touchcancel'
    const velocity = cancelled ? 0 : -done.speed.read(event.timeStamp) / done.height
    if (cancelled || restFor([0, 1], mover.value, velocity, done.height)) mover.to(1, velocity)
    else surface.ask(velocity)
  }

  // Content that arrives or changes page makes the sheet taller or shorter.
  // Its bottom stays; the top edge travels to its new place.
  let height = panel.offsetHeight
  const sizes = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(() => {
    const next = panel.offsetHeight
    const by = Math.max(-UNDER, next - height)
    height = next
    if (Math.abs(by) < 2 || surface.gone || mover.moving || drag || !motionAllowed()) return
    panel.animate([{ translate: `0 ${by}px` }, { translate: '0 0' }], { duration: 260, easing: 'cubic-bezier(.2,.8,.2,1)' })
  })
  sizes?.observe(panel, { box: 'border-box' })

  scrim.addEventListener('click', onScrim)
  panel.addEventListener('touchstart', down, { passive: true })
  panel.addEventListener('touchmove', move, { passive: false })
  panel.addEventListener('touchend', up)
  panel.addEventListener('touchcancel', up)

  return {
    depart: surface.depart,
    detach() {
      sizes?.disconnect()
      panel.removeEventListener('touchstart', down)
      panel.removeEventListener('touchmove', move)
      panel.removeEventListener('touchend', up)
      panel.removeEventListener('touchcancel', up)
      surface.detach()
      if (steady) panel.style.minHeight = ''
    },
  }
}

/**
 * The hook form: `panelRef` is a sheet for as long as `open` holds. An owner
 * that keeps its panel for a moment after a choice says so with `leaving`.
 */
export function usePhoneSheet(panelRef, close, open, leaving = false) {
  const latest = useRef(close)
  latest.current = close
  const sheet = useRef(null)
  useLayoutEffect(() => {
    if (!open || !panelRef.current) return undefined
    const mine = attachSheet(panelRef.current, () => latest.current?.())
    sheet.current = mine
    return () => {
      mine.detach()
      sheet.current = null
    }
  }, [open, panelRef])
  useLayoutEffect(() => { if (leaving) sheet.current?.depart() }, [leaving])
}
