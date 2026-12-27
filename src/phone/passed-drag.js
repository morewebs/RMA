// A plugin's page is a frame, and a frame keeps every touch that lands on it.
// Its bridge (public/plugin-bridge.js) tells the console about a sideways drag
// the page has no use for, and here that drag joins the drawer's own.

const HANDLER = { start: 'onPointerDown', move: 'onPointerMove', end: 'onPointerUp', cancel: 'onPointerCancel' }
// No real finger has this id.
const PASSED_ID = -7

let surface = null

/** The drawer takes passed drags for as long as it is there. */
export function takePassedDrags(frameRef, handlers) {
  const mine = { frameRef, handlers }
  surface = mine
  return () => { if (surface === mine) surface = null }
}

/** One step of a drag over `target`, in screen pixels and the page's own time. */
export function passDrag(target, { phase, x = 0, y = 0, at = 0 }) {
  const frame = surface?.frameRef.current
  if (!frame || !Object.hasOwn(HANDLER, phase)) return
  // Taken off the page mid-drag, it can still let go.
  if (phase !== 'cancel' && !frame.contains(target)) return
  surface.handlers[HANDLER[phase]]({
    passed: true,
    isPrimary: true,
    pointerId: PASSED_ID,
    pointerType: 'touch',
    button: 0,
    currentTarget: frame,
    target,
    clientX: x,
    clientY: y,
    timeStamp: at,
  })
}
