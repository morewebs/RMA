import { createSpeedometer } from './spring.js'

const CLAIM = 8
const BIAS = 1.2

// Things that use a sideways drag themselves. A list that does not says `data-swipe`.
const KEEPS_DRAG = 'input[type="range"], [role="slider"], [role="listbox"]:not([data-swipe]), [role="menu"], [data-swipe-ignore]'

/** Whether something between `target` and `root` can still scroll by `dx`. */
export function scrollsSideways(target, root, dx) {
  for (let el = target; el && el !== root; el = el.parentElement) {
    if (el.scrollWidth <= el.clientWidth + 1) continue
    if (!/(auto|scroll)/.test(getComputedStyle(el).overflowX)) continue
    if (dx < 0 ? el.scrollLeft + el.clientWidth < el.scrollWidth - 1 : el.scrollLeft > 1) return true
  }
  return false
}

/** What a drag that moved `dx`, `dy` is: 'x', 'y', or nothing yet. */
export function dragAxis(dx, dy) {
  const x = Math.abs(dx)
  const y = Math.abs(dy)
  if (Math.max(x, y) < CLAIM) return null
  return x > y * BIAS ? 'x' : 'y'
}

/**
 * One finger along one axis, as pointer handlers for a frame. `start` may
 * refuse the drag; `move` hears the distance from where it was claimed, so the
 * surface never jumps by the distance spent telling a drag from a tap.
 */
export function createDrag({ axis = 'x', may, start, move, end }) {
  let drag = null

  const finish = (event, cancelled) => {
    if (!drag || event.pointerId !== drag.id) return
    const done = drag
    drag = null
    if (!done.claimed) return
    end({ velocity: cancelled ? 0 : done.speed.read(event.timeStamp), cancelled })
  }

  return {
    get active() { return Boolean(drag?.claimed) },
    onPointerDown(event) {
      // A finger on the app itself ends a drag a plugin's page was reporting.
      if (drag?.passed && !event.passed) finish({ pointerId: drag.id }, true)
      // A single finger can still swipe between fitted pictures. As soon as
      // the second lands, the picture owns the pinch, not the file or page.
      if (drag && !event.isPrimary && event.pointerType === 'touch' && drag.target.closest?.('[data-pinch]')) {
        finish({ pointerId: drag.id }, true)
      }
      if (drag || !event.isPrimary || event.pointerType === 'mouse' || event.button !== 0) return
      // Something inside this frame follows the finger already.
      if ((event.nativeEvent ?? event).dragTaken) return
      if (event.target.closest?.(KEEPS_DRAG)) return
      const frame = event.currentTarget
      if (!frame.contains(event.target) || !may(event)) return
      drag = { id: event.pointerId, x: event.clientX, y: event.clientY, target: event.target, frame, passed: event.passed === true, claimed: false, speed: createSpeedometer() }
      drag.speed.add(event.timeStamp, axis === 'x' ? event.clientX : event.clientY)
    },
    onPointerMove(event) {
      if (!drag || event.pointerId !== drag.id) return
      const dx = event.clientX - drag.x
      const dy = event.clientY - drag.y
      const along = axis === 'x' ? event.clientX : event.clientY
      drag.speed.add(event.timeStamp, along)
      if (!drag.claimed) {
        const is = dragAxis(dx, dy)
        if (!is) return
        const delta = axis === 'x' ? dx : dy
        if (is !== axis || (axis === 'x' && scrollsSideways(drag.target, drag.frame, dx)) || start(delta) === false) {
          drag = null
          return
        }
        drag.claimed = true
        drag.origin = along
        // The release must not click whatever the drag began on.
        if (!drag.passed) drag.frame.setPointerCapture?.(event.pointerId)
      }
      move(along - drag.origin)
    },
    onPointerUp: (event) => finish(event, false),
    onPointerCancel: (event) => finish(event, true),
    onLostPointerCapture(event) {
      if (event.target === event.currentTarget) finish(event, true)
    },
  }
}
