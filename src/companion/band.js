// The living page headers: particles that drift and give way to the pointer,
// and small companions walking the floor. Pure steps.
//
// Adapted from MIT-licensed code, see THIRD-PARTY_NOTICES.md.

export const PUSH_RADIUS = 140
export const PUSH_SPEED = 90
export const BRIGHTEN_RADIUS = 200
export const WALK_SPEED = 28
export const GRAVITY = 900
export const HOP = 200
export const WALK_HOP = 70
export const POKE_HOP = 260
export const BAND_EMOTES = Object.freeze(['love', 'happy', 'wink', 'proud', 'surprised'])

const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v))

export const particleCount = (w, h) => Math.round(clamp((w * h) / 2600, 24, 90))

export function seedParticles(w, h, random = Math.random) {
  return Array.from({ length: particleCount(w, h) }, () => ({
    x: random() * w,
    y: random() * h,
    vx: (random() - 0.5) * 6,
    vy: -2 - random() * 6,
    r: 0.5 + random() * 1.4,
    depth: 0.35 + random() * 0.65,
    phase: random() * Math.PI * 2,
    white: random() < 0.35,
  }))
}

/** Moves one particle and answers how it is drawn now: { alpha, r }. */
export function stepParticle(p, dt, { w, h, t = 0, pointer = null, strength = 0, voice = 0 }) {
  p.x += p.vx * dt * p.depth
  p.y += p.vy * dt * p.depth * (1 + voice * 5)
  let alpha = (0.22 + 0.5 * (0.5 + 0.5 * Math.sin(t * (1.2 + p.depth) + p.phase))) * p.depth + voice * 0.35
  let r = p.r * (1 + voice * 0.6)
  if (pointer && strength > 0.01) {
    const dx = p.x - pointer.x
    const dy = p.y - pointer.y
    const d = Math.hypot(dx, dy)
    if (d < PUSH_RADIUS && d > 0.1) {
      const push = (1 - d / PUSH_RADIUS) * PUSH_SPEED * strength * dt
      p.x += (dx / d) * push
      p.y += (dy / d) * push
    }
    if (d < BRIGHTEN_RADIUS) {
      const near = (1 - d / BRIGHTEN_RADIUS) * strength
      alpha += near * 0.6
      r *= 1 + near * 0.8
    }
  }
  if (p.y < -4) p.y = h + 4
  if (p.y > h + 4) p.y = -4
  if (p.x < -4) p.x = w + 4
  if (p.x > w + 4) p.x = -4
  return { alpha: Math.min(1, alpha), r }
}

export const glowBreath = (t, voice = 0) => 0.85 + 0.15 * Math.sin(t * 0.9) + voice * 0.55

export function createWalker(spec, random = Math.random) {
  return { spec, x: 0, target: 0, dir: 1, hop: 0, hopV: 0, pause: 1 + random() * 2, nextEvent: 2 + random() * 4 }
}

export function placeWalker(walker, left, right) {
  const s = walker.spec.size
  walker.x = left + s / 2 + Math.max(0, right - left - s) * walker.spec.start
  walker.target = walker.x
}

/**
 * One step between `left` and `right`. Answers what the companion does now:
 * { emote } , { wave: true }, { landed: true } or nothing.
 */
export function stepWalker(walker, dt, left, right, random = Math.random) {
  const s = walker.spec.size
  const lo = left + s / 2
  const hi = Math.max(lo, right - s / 2)
  const did = {}
  walker.x = clamp(walker.x, lo, hi)
  walker.target = clamp(walker.target, lo, hi)
  if (walker.spec.roams !== false) {
    if (Math.abs(walker.target - walker.x) < 1) {
      walker.pause -= dt
      if (walker.pause <= 0) {
        walker.target = lo + random() * (hi - lo)
        walker.pause = 1.5 + random() * 3.5
      }
    } else {
      const step = Math.sign(walker.target - walker.x) * Math.min(Math.abs(walker.target - walker.x), WALK_SPEED * dt)
      walker.x += step
      walker.dir = Math.sign(step) || walker.dir
      // A little bounce in the walk.
      if (walker.hop === 0 && walker.hopV === 0) walker.hopV = WALK_HOP
    }
  }
  walker.nextEvent -= dt
  if (walker.nextEvent <= 0) {
    walker.nextEvent = 4 + random() * 6
    const roll = random()
    if (roll < 0.35) walker.hopV = HOP
    else if (roll < 0.6) did.emote = BAND_EMOTES[Math.floor(random() * BAND_EMOTES.length)]
    else if (roll < 0.75) did.wave = true
  }
  if (walker.hopV !== 0 || walker.hop > 0) {
    walker.hopV -= GRAVITY * dt
    walker.hop = Math.max(0, walker.hop + walker.hopV * dt)
    if (walker.hop === 0 && walker.hopV < 0) {
      walker.hopV = 0
      did.landed = true
    }
  }
  return did
}

export const pokeHit = (walker, x) => Math.abs(x - walker.x) < walker.spec.size * 0.4

// ---- a voice level, for whoever dictates ----

/** How loud, 0 to 1. The level eases up fast, down slowly, and fades unfed. */
export function createVoice(clock = () => performance.now()) {
  let goal = 0
  let at = -Infinity
  let level = 0
  return {
    set(next) {
      goal = clamp(next, 0, 1)
      at = clock()
    },
    step(dt) {
      const to = clock() - at > 250 ? 0 : goal
      level += (to - level) * Math.min(1, dt * (to > level ? 14 : 4))
      if (level < 0.001) level = 0
      return level
    },
  }
}

// ---- the pages ----

const who = (color, size, start, extra) => ({ color, size, start, ...extra })

/** Each page's colour (a MARK_COLORS name) and its cast. */
export const BANDS = Object.freeze({
  bots: { color: 'magenta', cast: [who('magenta', 56, 0.1), who('cyan', 50, 0.5), who('yellow', 46, 0.95)] },
  automations: { color: 'yellow', cast: [who('yellow', 56, 0.15, { state: 'running' }), who('blue', 48, 0.7)] },
  skills: { color: 'blue', cast: [who('blue', 56, 0.2, { state: 'thinking', roams: false }), who('green', 48, 0.8)] },
  plugins: { color: 'cyan', cast: [who('cyan', 54, 0.15), who('magenta', 46, 0.6), who('yellow', 42, 0.95)] },
  metrics: { color: 'green', cast: [who('green', 56, 0.3), who('blue', 46, 0.85, { state: 'asleep', roams: false })] },
})
