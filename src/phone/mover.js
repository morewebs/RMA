import { motionAllowed } from '../workspace-motion.js'
import { samples, settleTime, spring } from './spring.js'

const CROSSFADE = 120

/**
 * Moves the layers of one surface along a single value: 0 to 1 for a drawer or
 * a page. `paint(value)` answers `[[node, { transform, opacity }], ...]`.
 *
 * A finger sets the value directly. A release hands the rest of the travel to
 * the compositor as sampled keyframes, so it stays smooth while React renders
 * the page underneath, and `grab` stops it exactly where it is.
 */
export function createMover({ paint, physics, onRest, rest = 0.0015 }) {
  let value = 0
  let flight = null

  const put = (next) => {
    value = next
    for (const [node, styles] of paint(next)) if (node) Object.assign(node.style, styles)
  }

  const land = () => {
    const done = flight
    flight = null
    if (!done) return
    put(done.move.to)
    // The resting style is in place before the animation lets go of it.
    for (const animation of done.animations) animation.cancel()
    onRest?.(value)
  }

  const now = () => {
    if (!flight) return { value, velocity: 0 }
    const time = flight.animations[0]?.currentTime
    const t = Math.min(flight.duration, Number(time ?? performance.now() - flight.started))
    return { value: flight.move.at(t), velocity: flight.move.speed(t) }
  }

  const stop = () => {
    const at = now()
    const old = flight
    flight = null
    put(at.value)
    for (const animation of old?.animations ?? []) animation.cancel()
    return at
  }

  return {
    get value() { return now().value },
    /** Where it is going, or where it rests. */
    get target() { return flight ? flight.move.to : value },
    get moving() { return Boolean(flight) },
    /** Under a finger, or in place at once. */
    set(next) {
      if (flight) stop()
      put(next)
    },
    /** Stops where it is and answers that place. */
    grab: () => stop().value,
    to(target, velocity = null) {
      const from = flight ? stop() : { value, velocity: 0 }
      const move = spring({ from: from.value, to: target, velocity: velocity ?? from.velocity, ...physics })
      if (Math.abs(from.value - target) < rest) {
        put(target)
        onRest?.(target)
        return
      }
      const still = !motionAllowed()
      if (still) {
        // No travel: the end state arrives with a short fade.
        const canAnimate = typeof Element.prototype.animate === 'function'
        put(target)
        if (canAnimate) for (const [node] of paint(target)) node?.animate([{ opacity: 0.4 }, {}], { duration: CROSSFADE, easing: 'ease-out' })
        onRest?.(target)
        return
      }
      const duration = settleTime(move, rest)
      const frames = samples(move, duration).map(paint)
      const animations = frames[0].flatMap(([node], i) => (node
        ? [node.animate(frames.map((frame) => frame[i][1]), { duration, easing: 'linear', fill: 'both' })]
        : []))
      flight = { move, duration, animations, started: performance.now() }
      const mine = flight
      const finish = () => { if (flight === mine) land() }
      if (animations[0]) animations[0].finished.then(finish, () => {})
      else finish()
    },
    /** Drops everything it painted, for a layout without this surface. */
    clear() {
      const old = flight
      flight = null
      for (const animation of old?.animations ?? []) animation.cancel()
      for (const [node, styles] of paint(value)) for (const key of Object.keys(styles)) if (node) node.style[key] = ''
    },
  }
}
