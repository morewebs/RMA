// How this computer feels, as the companion shows it: busy, hot, full, tired or
// asleep, each eased in and laid over whatever state it is in. Set `target`;
// the engine calls step() before it smooths, and the drawing asks for the rest.
//
// The mood layer is adapted from MIT-licensed code, see THIRD-PARTY_NOTICES.md.

import { MARK_COLORS } from '../brand-mark.js'
import { Ease } from './eases.js'
import { parseColor, rgba } from './palette.js'

export const CALM = Object.freeze({ busy: 0, hot: 0, full: 0, tired: 0, asleep: false })
export const MAX_DROPS = 28
const GRAVITY = 6
const SHOWS = new Set(['idle', 'running', 'thinking', 'searching', 'finished'])
const RESTING = new Set(['idle', 'finished'])
const LEVELS = ['busy', 'hot', 'full', 'tired']

export class MoodLayer {
  constructor({ random = Math.random } = {}) {
    this.random = random
    this.target = CALM
    this.busyLevel = 0
    this.hot = 0
    this.full = 0
    this.tired = 0
    this.sleeping = false
    this.drops = []
    this.offset = { x: 0, y: 0 }
    this.hop = { from: 0, to: 0, start: 0, duration: 0.2, height: 0, rest: 0, landed: true }
    this.look = { x: 0, y: 0 }
    this.nextDrop = 0
    this.nextYawn = 0
    this.nextLook = 0
    this.nextBlink = 0
    this.moving = false
  }

  between(a, b) {
    return a + this.random() * (b - a)
  }

  level(name) {
    return name === 'busy' ? this.busyLevel : this[name]
  }

  get busy() {
    return this.moving || this.drops.length > 0 || this.busyLevel > 0.02 || this.hot > 0.02
  }

  // What each level is heading for in this state: minis have no mood at all.
  wanted(engine) {
    const shows = !engine.isMini && SHOWS.has(engine.state)
    const resting = !engine.isMini && RESTING.has(engine.state)
    return {
      busy: shows ? this.target.busy : 0,
      hot: shows ? this.target.hot : 0,
      full: shows ? this.target.full : 0,
      tired: resting ? this.target.tired : 0,
      asleep: resting && this.target.asleep,
    }
  }

  ownEye(engine) {
    return [null, 'tired', 'closed'].includes(engine.eyeOverride)
  }

  holdEye(engine, shape, now) {
    if (!this.ownEye(engine)) return
    engine.eyeOverride = shape
    engine.eyeOverrideUntil = now + 0.4
  }

  /** Reduced motion: the face only, nothing that moves. */
  still(engine, now) {
    const want = this.wanted(engine)
    for (const name of LEVELS) this[name === 'busy' ? 'busyLevel' : name] = want[name]
    this.sleeping = want.asleep
    this.drops = []
    this.offset = { x: 0, y: 0 }
    this.moving = false
    if (want.asleep) this.holdEye(engine, 'closed', now)
    else if (want.tired > 0.5) this.holdEye(engine, 'tired', now)
  }

  step(engine, dt, now) {
    const want = this.wanted(engine)
    const k = 1 - Math.pow(0.25, dt)
    let moving = false
    for (const name of LEVELS) {
      const key = name === 'busy' ? 'busyLevel' : name
      this[key] += (want[name] - this[key]) * k
      if (Math.abs(want[name] - this[key]) > 0.005) moving = true
    }
    this.moving = moving
    this.sleeping = want.asleep

    this.stress(engine, now)

    if (this.full > 0.02) {
      engine.tgSx *= 1 + 0.07 * this.full
      engine.tgSy *= 1 - 0.035 * this.full
    }

    if (now > this.nextDrop) {
      if (this.busyLevel > 0.4) {
        this.throwDrop(now)
        if (this.random() < 0.35) this.throwDrop(now)
        this.nextDrop = now + this.between(0.18, 0.4)
      } else if (this.hot > 0.6) {
        this.throwDrop(now)
        this.nextDrop = now + this.between(0.6, 1.1)
      } else {
        this.nextDrop = now + 0.3
      }
    }
    this.drops = this.drops.filter((d) => {
      const age = now - d.born
      return age <= 1.6 && d.y + d.vy * age + (GRAVITY * age * age) / 2 <= 1.05
    })

    if (this.sleeping) {
      this.holdEye(engine, 'closed', now)
      engine.tgYaw = 0
      engine.tgPitch = -0.14
      if (now > this.nextYawn) {
        engine.emit('z', 1)
        this.nextYawn = now + 1.6
      }
    } else if (this.tired > 0.5) {
      this.holdEye(engine, 'tired', now)
      engine.tgPitch -= 0.06 * this.tired
      if (now > this.nextYawn) {
        // The first deadline only arms it.
        if (this.nextYawn > 0) engine.triggerEmote('yawn')
        this.nextYawn = now + this.between(24, 36)
      }
    }
  }

  // A processor at full load: short hops from side to side, darting eyes.
  stress(engine, now) {
    const level = this.busyLevel
    const hop = this.hop
    if (level <= 0.02 && Math.abs(hop.to) <= 0.005 && hop.landed) {
      this.offset = { x: 0, y: 0 }
      return
    }
    const progress = hop.duration > 0 ? Math.min(1, (now - hop.start) / hop.duration) : 1
    if (progress >= 1) {
      if (!hop.landed) {
        hop.landed = true
        engine.anim('sy', [[0.86, 60, Ease.out], [1, 140, Ease.out]])
        engine.anim('sx', [[1.1, 60, Ease.out], [1, 140, Ease.out]])
      }
      if (now > hop.start + hop.duration + hop.rest) {
        let next = 0
        if (level > 0.3) {
          next = this.between(-0.28, 0.28)
          // Never twice nearly the same spot.
          if (Math.abs(next - hop.to) < 0.12) next = hop.to > 0 ? hop.to - 0.2 : hop.to + 0.2
        }
        this.hop = {
          from: hop.to, to: next, start: now, duration: this.between(0.22, 0.4),
          height: level > 0.3 ? this.between(0.07, 0.18) : 0.05, rest: this.between(0.1, 0.55), landed: false,
        }
      }
    }
    const h = this.hop
    const q = Math.min(1, h.duration > 0 ? (now - h.start) / h.duration : 1)
    const eased = q < 0.5 ? 2 * q * q : 1 - Math.pow(-2 * q + 2, 2) / 2
    const lift = Math.sin(Math.PI * q) * h.height * (h.landed ? 0 : 1)
    const amount = Math.min(1, level * 1.4)
    const tremble = Math.min(1, level * 1.3)
    this.offset = {
      x: (h.from + (h.to - h.from) * eased) * amount + Math.sin(now * 63) * 0.012 * tremble,
      y: -lift * amount + Math.cos(now * 51) * 0.01 * tremble,
    }
    if (!h.landed) engine.tgTilt += (h.to >= h.from ? 1 : -1) * 0.12 * Math.sin(Math.PI * q) * amount

    if (level <= 0.3) return
    if (now > this.nextLook) {
      const back = this.random() < 0.3
      this.look = { x: back ? -this.look.x * 0.8 : this.between(-0.85, 0.85), y: this.between(-0.3, 0.18) }
      this.nextLook = now + this.between(0.16, 0.45)
    }
    engine.tgYaw = this.look.x
    engine.tgPitch = this.look.y
    // Snap there faster than a calm look.
    if (!engine.locks.has('yaw')) engine.yaw += (engine.tgYaw - engine.yaw) * 0.2 * amount
    if (!engine.locks.has('pitch')) engine.pitch += (engine.tgPitch - engine.pitch) * 0.2 * amount
    if (now > this.nextBlink) {
      if (this.nextBlink > 0 && !engine.locks.has('open')) {
        if (this.random() < 0.3) {
          engine.anim('open', [[0.06, 60, Ease.inOut], [1, 90, Ease.out], [0.06, 60, Ease.inOut], [1, 120, Ease.out]])
        } else engine.blink()
      }
      this.nextBlink = now + this.between(1, 2.4)
    }
  }

  throwDrop(now) {
    const side = this.random() < 0.5 ? -1 : 1
    const small = this.random() < 0.3
    this.drops.push({
      x: side * this.between(0.92, 1.05), y: this.between(-0.5, -0.25),
      vx: side * this.between(0.5, 1), vy: -this.between(1.5, 2.4),
      born: now, size: small ? this.between(0.09, 0.13) : this.between(0.15, 0.26),
    })
    if (this.drops.length > MAX_DROPS) this.drops.shift()
  }

  /** The flush of a warm computer, over the body. */
  drawBody(ctx, engine, { core, palette }) {
    if (this.hot <= 0.01 || engine.morph >= 0.5 || engine.isMini) return
    const red = palette.state('failed')
    const g = ctx.createLinearGradient(0, core, 0, -core * 0.6)
    g.addColorStop(0, rgba(red, 0.42 * this.hot * (1 - engine.morph * 2)))
    g.addColorStop(1, rgba(red, 0))
    ctx.beginPath()
    ctx.arc(0, 0, core, 0, Math.PI * 2)
    ctx.fillStyle = g
    ctx.fill()
  }

  /** Sweat drops and heat waves, over the figure. */
  draw(ctx, engine, { R, cx, cy, palette }) {
    if (engine.isMini || engine.morph >= 0.3) return
    const now = engine.clock()
    ctx.fillStyle = MARK_COLORS.cyan
    for (const d of this.drops) {
      const age = now - d.born
      const y = d.y + d.vy * age + (GRAVITY * age * age) / 2
      const s = R * d.size
      ctx.save()
      ctx.globalAlpha = Math.max(0, Math.min(1, age / 0.06, (1.05 - y) / 0.25))
      ctx.translate(cx + (d.x + d.vx * age) * R, cy + y * R)
      ctx.rotate(Math.atan2(d.vy + GRAVITY * age, d.vx) - Math.PI / 2)
      ctx.beginPath()
      ctx.moveTo(0, -s * 1.15)
      ctx.quadraticCurveTo(s * 0.9, s * 0.2, 0, s * 0.7)
      ctx.quadraticCurveTo(-s * 0.9, s * 0.2, 0, -s * 1.15)
      ctx.fill()
      ctx.restore()
    }
    if (this.hot <= 0.5) return
    ctx.strokeStyle = rgba(palette.state('approval') ?? parseColor(MARK_COLORS.orange))
    ctx.lineWidth = Math.max(1, R * 0.07)
    ctx.lineCap = 'round'
    const t = now - engine.t0
    for (let i = 0; i < 3; i++) {
      const rise = (t * 0.6 + i * 0.33) % 1
      const top = cy - R * 1.18 - R * 0.55 * rise
      ctx.save()
      ctx.globalAlpha = (this.hot - 0.5) * 2 * Math.sin(rise * Math.PI)
      ctx.beginPath()
      for (let s = 0; s <= 12; s++) {
        const f = s / 12
        const x = cx + (i - 1) * R * 0.42 + Math.sin(t * 3 + i * 1.7 + f * 6) * R * 0.07
        if (s === 0) ctx.moveTo(x, top)
        else ctx.lineTo(x, top - f * R * 0.5)
      }
      ctx.stroke()
      ctx.restore()
    }
  }
}
