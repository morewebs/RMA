// Springs for the phone's moving surfaces. Pure: no DOM, tested on its own.
//
// A spring is solved in closed form, so where a surface is and how fast it
// goes are known at any moment: a finger can catch it mid-flight, and a
// flick's speed carries into the rest of the travel.

export const SPRINGS = {
  // Critically damped: the drawer and the pages arrive without overshoot.
  drawer: { stiffness: 420, damping: 41 },
  page: { stiffness: 380, damping: 39 },
  // A sheet may settle a little.
  sheet: { stiffness: 400, damping: 36 },
}

/** A move from `from` to `to`, starting at `velocity` (units per second). */
export function spring({ from, to, velocity = 0, stiffness, damping }) {
  const start = from - to
  const w = Math.sqrt(stiffness)
  const zeta = damping / (2 * w)
  let offset
  if (zeta < 1) {
    const wd = w * Math.sqrt(1 - zeta * zeta)
    const b = (velocity + zeta * w * start) / wd
    offset = (t) => Math.exp(-zeta * w * t) * (start * Math.cos(wd * t) + b * Math.sin(wd * t))
  } else {
    // At or past critical damping; the ratio is held at 1, which is as slow
    // to arrive as any surface here should be.
    const b = velocity + w * start
    offset = (t) => Math.exp(-w * t) * (start + b * t)
  }
  const at = (ms) => to + offset(ms / 1000)
  // Two neighbouring points are speed enough, and hold for either formula.
  const speed = (ms) => (offset(ms / 1000 + 0.0005) - offset(ms / 1000)) / 0.0005
  return { at, speed, from, to }
}

/** How long until the move stays within `rest` of its end, in ms. */
export function settleTime(move, rest, longest = 900) {
  let last = 0
  for (let t = 0; t <= longest; t += 8) {
    if (Math.abs(move.at(t) - move.to) > rest) last = t
  }
  return Math.min(longest, last + 8)
}

/** Evenly spaced positions along a move, the last one exactly its end. */
export function samples(move, duration, step = 1000 / 60) {
  const count = Math.max(2, Math.ceil(duration / step) + 1)
  return Array.from({ length: count }, (_, i) =>
    i === count - 1 ? move.to : move.at((duration * i) / (count - 1)))
}

// A release is judged on where the finger was going, not only on where it was.
const PROJECT = 0.15
const FLICK = 400

/**
 * Which of `stops` a released surface goes to. `position` and `velocity` share
 * the stops' unit; `px` is how many pixels one unit is, so a flick is the same
 * speed under the finger whatever the surface's size.
 */
export function restFor(stops, position, velocity, px = 1) {
  const sorted = [...stops].sort((a, b) => a - b)
  if (Math.abs(velocity * px) > FLICK) {
    return velocity > 0
      ? sorted.find((stop) => stop > position) ?? sorted.at(-1)
      : sorted.findLast((stop) => stop < position) ?? sorted[0]
  }
  const aim = position + velocity * PROJECT
  return sorted.reduce((best, stop) => (Math.abs(stop - aim) < Math.abs(best - aim) ? stop : best))
}

/** A drag past the last stop still answers, but less and less. */
export function resist(position, min, max, give = 0.35) {
  if (position < min) return min + (position - min) * give
  if (position > max) return max + (position - max) * give
  return position
}

/** The finger's recent speed. Old points are dropped, so a pause ends a flick. */
export function createSpeedometer(span = 80) {
  let points = []
  return {
    add(at, value) {
      points.push({ at, value })
      points = points.filter((point) => at - point.at <= span)
    },
    /** Units per second at `now`. */
    read(now) {
      const recent = points.filter((point) => now - point.at <= span)
      if (recent.length < 2) return 0
      const first = recent[0]
      const last = recent.at(-1)
      const ms = last.at - first.at
      return ms > 0 ? ((last.value - first.value) / ms) * 1000 : 0
    },
  }
}
