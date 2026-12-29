// An open file under a finger. Sideways leads to the next picture and to the
// one before; from the edge, or where there is none before, it leads back.

import { haptic } from '../../haptics.js'
import { createDrag } from '../../phone/drag.js'
import { motionAllowed } from '../../workspace-motion.js'

const EDGE = 28
const ENOUGH = 56
const FAST = 0.35
const OUT_MS = 130

/** `near` says which neighbours there are, `go` shows one and `back` leaves. Answers the way to stop. */
export function swipeFile(box, { near, go, back }) {
  let at = 0
  let leaving = false
  let fromEdge = false
  const move = (x) => { at = x; box.style.transform = x ? `translate3d(${x}px, 0, 0)` : '' }
  const slide = (to, ms) => {
    const from = at
    move(to)
    return motionAllowed() ? box.animate([{ transform: `translate3d(${from}px, 0, 0)` }, { transform: `translate3d(${to}px, 0, 0)` }], { duration: ms, easing: 'cubic-bezier(.22,.72,.18,1)' }).finished : Promise.resolve()
  }
  const drag = createDrag({
    may: (event) => { fromEdge = event.clientX <= EDGE; return !leaving },
    start: (dx) => dx > 0 || near().after || near().before,
    move: (dx) => move(dx < 0 && !near().after ? dx * 0.25 : dx),
    end({ velocity, cancelled }) {
      const by = at < 0 ? 1 : -1
      const enough = Math.abs(at) > ENOUGH || (Math.abs(velocity) > FAST && Math.sign(velocity) === Math.sign(at))
      if (cancelled || !enough || (by > 0 && !near().after)) return void slide(0, 180)
      haptic('tick')
      leaving = true
      const leaves = by < 0 && (fromEdge || !near().before)
      slide(-by * box.clientWidth, OUT_MS).then(() => {
        if (leaves) return back()
        go(by)
        // Where nothing took its place it is shown again.
        setTimeout(() => { leaving = false; move(0) }, 200)
      }, () => {})
    },
  })
  const down = (event) => {
    drag.onPointerDown(event)
    // The page under it would open its menu, or close, with the same finger.
    event.dragTaken = true
  }
  const listeners = { pointerdown: down, pointermove: drag.onPointerMove, pointerup: drag.onPointerUp, pointercancel: drag.onPointerCancel, lostpointercapture: drag.onLostPointerCapture }
  for (const [type, listener] of Object.entries(listeners)) box.addEventListener(type, listener)
  return () => { for (const [type, listener] of Object.entries(listeners)) box.removeEventListener(type, listener) }
}
