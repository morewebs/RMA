// The companion's body: what it is doing, how it moves and when it blinks. No
// DOM. Time comes from clock() in seconds and chance from random(), and every
// delayed step sits in a timeline that update() walks, so a test is exact and a
// hidden window never fires stray timers.
//
// Parts of the tweens and particles are adapted from MIT-licensed code, see
// THIRD-PARTY_NOTICES.md.

import { danceTransform, stepDanceLevel } from './dance.js'
import { Ease, clamp } from './eases.js'
import { EMOTE_EYE, STATES } from './states.js'

const TAU = Math.PI * 2

export const BLINK_FIRST = [1.5, 3.5]
export const BLINK_EVERY = [2.2, 5.4]
export const BLINK_DOUBLE = 0.22
export const POKE_WINDOW = 1.7
export const POKES_TO_DIZZY = 3

export class CompanionEngine {
  constructor({ clock = () => performance.now() / 1000, random = Math.random, mini = false, cue = () => {} } = {}) {
    this.clock = clock
    this.random = random
    this.cue = cue
    this.isMini = mini
    this.reduced = false
    this.moodLayer = null
    this.onDizzy = null
    // Set by whatever draws the companion, so a change can restart its frames.
    this.onWake = null

    this.yaw = 0; this.pitch = 0; this.roll = 0; this.tilt = 0; this.open = 1
    this.sx = 1; this.sy = 1; this.oy = 0; this.ox = 0
    this.tint = 0; this.morph = 0; this.wave = 0; this.blush = 0; this.es = 1; this.badgeS = 0
    this.tgYaw = 0; this.tgPitch = 0; this.tgTilt = 0; this.tgSy = 1; this.tgSx = 1; this.tgEs = 1
    this.lookX = 0; this.lookY = 0

    // The look (outfit): `look` is what is drawn; it changes once the old one left.
    this.look = null
    this.lookTarget = null
    this.lookPresence = 0
    this.physDx = 0; this.physDy = 0; this.physVx = 0; this.physVy = 0
    this.prevYaw = 0; this.prevOy = 0; this.prevRoll = 0

    this.slotH = 0; this.slotHTarget = 0; this.slotHVel = 0; this.isChewing = false
    this.isDancing = false
    this.wantsDance = false
    this.dancingLevel = 0

    this.state = 'idle'
    this.cfg = STATES.idle
    // Where the colour is headed; `mix` walks from the previous state to it.
    this.colorFrom = 'idle'
    this.colorTo = 'idle'
    this.mix = 1

    this.eyeOverride = null
    this.eyeOverrideUntil = 0
    this.permanentEye = null
    this.permanentEmote = null
    this.miniNextBehavior = 0

    this.badge = null
    this.badgeKey = 'none'
    this.badgeToken = 0
    this.updateHint = false

    this.tweens = new Map()
    this.locks = new Set()
    this.particles = []
    this.timeline = []

    const now = clock()
    this.t0 = now - random() * 5
    this.nextBlink = now + BLINK_FIRST[0] + random() * (BLINK_FIRST[1] - BLINK_FIRST[0])
    this.lastAmbient = now
    this.waveStart = 0
    this.waveUntil = 0
    this.greetToken = 0
    this.pokes = []
    this.miniLook = { x: 0, y: 0 }
    this.miniLookNext = 0
  }

  // ---- time ----

  after(ms, fn) {
    this.timeline.push({ at: this.clock() + ms / 1000, fn })
    this.onWake?.()
  }

  runDue(now) {
    // A step may add another that is already due, so take one at a time.
    for (;;) {
      let next = -1
      for (let i = 0; i < this.timeline.length; i++) {
        if (this.timeline[i].at <= now + 1e-9 && (next < 0 || this.timeline[i].at < this.timeline[next].at)) next = i
      }
      if (next < 0) return
      this.timeline.splice(next, 1)[0].fn()
    }
  }

  anim(prop, keys, done) {
    this.onWake?.()
    if (this.reduced) {
      this[prop] = keys[keys.length - 1][0]
      this.tweens.delete(prop)
      this.locks.delete(prop)
      done?.()
      return
    }
    this.tweens.set(prop, { keys, index: 0, from: this[prop], start: this.clock(), done })
    this.locks.add(prop)
  }

  stepTweens(now) {
    for (const [prop, tw] of [...this.tweens]) {
      if (this.tweens.get(prop) !== tw) continue
      const [target, ms, ease] = tw.keys[tw.index]
      const p = ms <= 0 ? 1 : clamp(((now - tw.start) * 1000) / ms + 1e-9, 0, 1)
      this[prop] = tw.from + (target - tw.from) * ease(p)
      if (p < 1) continue
      this[prop] = target
      tw.from = target
      tw.index += 1
      tw.start = now
      if (tw.index >= tw.keys.length) {
        this.tweens.delete(prop)
        this.locks.delete(prop)
        tw.done?.()
      }
    }
  }

  /** Reduced motion: everything still in flight lands, and stays still. */
  setReduced(on) {
    if (this.reduced === Boolean(on)) return
    this.reduced = Boolean(on)
    this.isDancing = this.wantsDance && !this.reduced
    if (!this.reduced) return
    for (const [prop, tw] of [...this.tweens]) {
      this[prop] = tw.keys[tw.keys.length - 1][0]
      this.tweens.delete(prop)
      this.locks.delete(prop)
      tw.done?.()
    }
    this.particles = []
    this.roll = 0
    this.yaw = 0; this.pitch = 0; this.sx = 1; this.sy = 1; this.oy = 0; this.ox = 0
    this.dancingLevel = 0
    // A frame may never come: the colour and a badge waiting to swap land now.
    this.mix = 1
    this.badgeToken++
    this.badge = this.stateBadge()
    this.badgeS = this.badge ? 1 : 0
    this.badgeKey = this.badge ? `${this.badge.kind}-${this.badge.state}` : 'none'
  }

  // ---- state ----

  setState(next, force = false) {
    if (!STATES[next] || (this.state === next && !force)) return
    const prev = this.state
    this.state = next
    this.cfg = STATES[next]
    this.colorFrom = this.colorTo
    this.colorTo = next
    this.mix = this.reduced ? 1 : 0
    this.onWake?.()
    if (!this.locks.has('tint')) this.tint = this.cfg.tint
    if (!this.locks.has('tilt')) {
      this.tgTilt = this.cfg.tilt
      if (this.reduced) this.tilt = this.cfg.tilt
    }
    this.setBadge(this.stateBadge())

    switch (next) {
      case 'finished':
        this.doRoll(950, 1)
        this.after(500, () => this.emit('spark', 5))
        break
      case 'failed':
        this.anim('ox', [[0.08, 50, Ease.out], [-0.08, 70, Ease.inOut], [0.05, 70, Ease.inOut], [0, 90, Ease.out]])
        break
      case 'approval':
        this.anim('oy', [[-0.2, 150, Ease.out], [0, 300, Ease.back]])
        break
      case 'dizzy':
        this.doRoll(1300, 2)
        break
      case 'question':
        this.blink()
        break
      case 'limited':
        this.emit('sweat', 1)
        break
      default:
        if (prev !== 'idle' || next !== 'idle') this.blink()
    }
  }

  setUpdateHint(on) {
    if (this.updateHint === Boolean(on)) return
    this.updateHint = Boolean(on)
    this.setBadge(this.stateBadge())
  }

  /** The update arrow shows only over an idle or sleeping companion. */
  get showsUpdateHint() {
    return this.updateHint && (this.state === 'idle' || this.state === 'asleep')
  }

  stateBadge() {
    if (this.showsUpdateHint) return { kind: 'arrow', state: 'update' }
    return this.cfg.badge ? { kind: this.cfg.badge, state: this.state } : null
  }

  setBadge(badge) {
    this.onWake?.()
    const key = badge ? `${badge.kind}-${badge.state}` : 'none'
    if (key === this.badgeKey) return
    this.badgeKey = key
    const token = ++this.badgeToken
    if (this.reduced) {
      this.badge = badge
      this.badgeS = badge ? 1 : 0
      return
    }
    this.anim('badgeS', [[0, 90, Ease.inOut]])
    this.after(100, () => {
      if (token !== this.badgeToken) return
      this.badge = badge
      if (badge) this.anim('badgeS', [[1, 280, Ease.back]])
    })
  }

  // ---- gestures ----

  blink() {
    if (this.reduced || this.locks.has('open')) return
    this.anim('open', [[0.06, 70, Ease.inOut], [1, 130, Ease.out]])
  }

  squash() {
    if (this.reduced) return
    this.physVy += 0.6
    this.anim('sy', [[0.78, 70, Ease.out], [1.1, 130, Ease.out], [1, 170, Ease.inOut]])
    this.anim('sx', [[1.16, 70, Ease.out], [0.95, 130, Ease.out], [1, 170, Ease.inOut]])
  }

  /** The slot opens, takes what was dropped, chews and closes. */
  gulp() {
    this.slotHTarget = 0.42
    this.after(460, () => {
      this.slotHTarget = 0
      this.isChewing = true
      this.after(800, () => { this.isChewing = false })
    })
    this.anim('sy', [[0.78, 80, Ease.out], [1.18, 130, Ease.out], [1, 220, Ease.back]])
    this.anim('sx', [[1.28, 80, Ease.out], [0.92, 130, Ease.out], [1, 220, Ease.back]])
    this.blink()
  }

  animateMorph(target, ms = target > 0.5 ? 550 : 650) {
    this.anim('morph', [[target, ms, Ease.inOut]])
  }

  resetMorph() {
    this.tweens.delete('morph')
    this.locks.delete('morph')
    this.morph = 0
  }

  poke() {
    this.interruptGreet()
    if (this.state === 'dizzy') return
    const now = this.clock()
    this.pokes = this.pokes.filter((at) => now - at < POKE_WINDOW)
    this.pokes.push(now)
    this.cue('companion-poke')
    this.squash()
    if (!this.reduced) {
      this.physVy -= 1.2
      this.physVx += this.random() < 0.5 ? 0.7 : -0.7
    }
    if (this.pokes.length >= POKES_TO_DIZZY) {
      this.pokes = []
      this.onDizzy?.()
      return
    }
    this.eyeOverride = 'line'
    this.eyeOverrideUntil = now + 0.8
    this.after(60, () => this.cue('companion-annoyed'))
  }

  doRoll(ms, turns) {
    if (this.reduced) return
    this.roll = 0
    this.anim('roll', [[TAU * turns, ms, Ease.inOut]], () => { this.roll = 0 })
  }

  /** The wave: the top-right arc of the ring lifts off and rocks. */
  greet() {
    const now = this.clock()
    const token = ++this.greetToken
    const mine = (fn) => () => { if (this.greetToken === token) fn() }
    if (this.reduced) {
      this.cue('companion-greeting')
      return
    }
    this.waveStart = now + 0.45
    this.waveUntil = now + 1.55
    this.physVx += 0.2
    this.eyeOverride = 'happy'
    this.eyeOverrideUntil = now + 2
    this.anim('oy', [[-0.06, 220, Ease.out], [0, 220, Ease.back]])
    this.after(250, mine(() => {
      this.anim('wave', [[1, 280, Ease.out]])
      this.anim('sy', [[0.95, 100, Ease.out], [1, 260, Ease.back]])
      this.anim('sx', [[1.04, 100, Ease.out], [1, 260, Ease.back]])
      this.cue('companion-greeting')
    }))
    this.after(550, mine(() => this.blink()))
    this.after(1500, mine(() => this.blink()))
    this.after(1550, mine(() => {
      this.waveUntil = 0
      this.anim('wave', [[0, 200, Ease.inOut]])
    }))
    this.after(1750, mine(() => {
      this.eyeOverride = 'happy'
      this.eyeOverrideUntil = this.clock() + 0.3
    }))
  }

  interruptGreet() {
    if (this.wave <= 0.01 && this.clock() >= this.waveUntil) return
    this.greetToken++
    this.waveUntil = 0
    this.waveStart = 0
    this.anim('wave', [[0, 150, Ease.inOut]])
  }

  triggerEmote(emote, duration = 1.8) {
    if (!EMOTE_EYE[emote]) return
    const now = this.clock()
    this.eyeOverride = EMOTE_EYE[emote]
    this.eyeOverrideUntil = now + duration
    this.onWake?.()
    const hold = (value, trim) => [value, Math.max(0, (duration - trim) * 1000), Ease.lin]

    switch (emote) {
      case 'love':
        if (!this.reduced) this.anim('blush', [[1, 300, Ease.out], hold(1, 0.6), [0, 300, Ease.inOut]])
        this.emit('love', 4)
        this.anim('oy', [[-0.1, 160, Ease.out], [0, 300, Ease.back]])
        break
      case 'surprised':
        this.anim('oy', [[-0.3, 140, Ease.out], [0, 380, Ease.back]])
        this.anim('es', [[1.25, 120, Ease.out], [1, 500, Ease.inOut]])
        break
      case 'proud':
        this.emit('star', 5)
        if (!this.reduced) {
          this.anim('tilt', [[-0.14, 220, Ease.out], hold(-0.14, 0.5), [0, 280, Ease.inOut]])
          this.anim('blush', [[0.7, 250, Ease.out], hold(0.7, 0.5), [0, 300, Ease.inOut]])
        }
        break
      case 'wink':
        if (!this.reduced) this.anim('tilt', [[0.12, 160, Ease.out], hold(0.12, 0.4), [0, 240, Ease.inOut]])
        break
      case 'yawn':
        this.anim('sy', [[1.12, 500, Ease.inOut], [1, 500, Ease.inOut]])
        this.anim('sx', [[0.94, 500, Ease.inOut], [1, 500, Ease.inOut]])
        this.after(700, () => {
          this.eyeOverride = 'closed'
          this.emit('z', 2)
        })
        break
      case 'happy':
        this.anim('blush', [[0.6, 200, Ease.out], [0, 600, Ease.inOut]])
        break
      case 'annoyed':
        this.eyeOverrideUntil = now + 0.8
        this.after(60, () => this.cue('companion-annoyed'))
        break
    }
  }

  emit(type, count) {
    if (this.reduced) return
    const z = type === 'z' ? 1 : 0
    const r = this.random
    for (let i = 0; i < count; i++) {
      this.particles.push({
        type,
        x: (r() - 0.5) * 0.9 + 0.55 * z,
        y: -0.7 - r() * 0.2,
        vx: (r() - 0.5) * 0.35 + 0.18 * z,
        vy: -(0.45 + r() * 0.35),
        age: -i * 0.14,
        life: 1.3 + r() * 0.5,
        rot: r() * TAU,
        size: 0.15 + r() * 0.08,
      })
    }
  }

  setPermanentEmote(emote) {
    this.permanentEmote = emote
    const now = this.clock()
    this.miniNextBehavior = now + 0.8 + this.random() * 1.7
    if (emote === 'wink') return
    this.permanentEye = emote ? EMOTE_EYE[emote] : null
    if (this.permanentEye) {
      this.eyeOverride = this.permanentEye
      this.eyeOverrideUntil = Number.POSITIVE_INFINITY
    } else if (this.eyeOverrideUntil === Number.POSITIVE_INFINITY) {
      this.eyeOverride = null
      this.eyeOverrideUntil = 0
    }
  }

  setDancing(on) {
    this.wantsDance = Boolean(on)
    const next = this.wantsDance && !this.reduced
    if (next === this.isDancing) return
    this.isDancing = next
    this.onWake?.()
  }

  /** Where the eyes are drawn to, each axis -1 to 1. */
  lookAt(x, y) {
    if (x === this.lookX && y === this.lookY) return
    this.lookX = x
    this.lookY = y
    this.onWake?.()
  }

  /** Puts a look on: the old one leaves (180 ms), the new one drops in (350 ms). */
  setLook(next, animated = true) {
    const look = next ?? null
    this.onWake?.()
    if ((look?.id ?? null) === (this.lookTarget?.id ?? null)) {
      this.lookTarget = look
      if (this.look && look) this.look = look
      return
    }
    this.lookTarget = look
    this.tweens.delete('lookPresence')
    this.locks.delete('lookPresence')
    const enter = () => {
      this.look = look
      this.anim('lookPresence', [[1, 350, Ease.inOut]], () => this.squash())
    }
    if (!animated || this.reduced) {
      this.look = look
      this.lookPresence = look ? 1 : 0
    } else if (!look) {
      this.anim('lookPresence', [[0, 180, Ease.inOut]], () => { this.look = null })
    } else if (!this.look) {
      this.lookPresence = 0
      enter()
    } else {
      this.anim('lookPresence', [[0, 180, Ease.inOut]], enter)
    }
  }

  /** Wearing something visible: the whole figure turns as one piece when it rolls. */
  get rigidRoll() {
    return !this.isMini && this.look != null && this.lookPresence > 0.05
  }

  /** True while anything still moves; the frame loop stops asking when it is false. */
  get busy() {
    if (this.reduced) return false
    return (
      this.tweens.size > 0 || this.particles.length > 0 || this.timeline.length > 0 ||
      this.cfg.bounces || this.cfg.scans || this.cfg.breathes || this.cfg.zz || this.cfg.sweat ||
      this.isMini || this.isDancing || this.dancingLevel > 0.001 || this.mix < 0.997 ||
      Math.abs(this.tgYaw - this.yaw) > 0.002 || Math.abs(this.tgPitch - this.pitch) > 0.002 ||
      Math.abs(this.tgTilt - this.tilt) > 0.002 || Math.abs(this.tgSy - this.sy) > 0.002 ||
      Math.abs(this.tgSx - this.sx) > 0.002 || Math.abs(this.tgEs - this.es) > 0.002 ||
      this.slotH > 0.001 || Math.abs(this.slotHVel) > 0.001 ||
      (this.moodLayer?.busy === true) ||
      (this.look != null && (Math.abs(this.physVx) > 0.01 || Math.abs(this.physVy) > 0.01))
    )
  }

  /** Seconds until the next thing an idle companion does on its own (a blink, an emote ending). */
  nextEventIn() {
    const now = this.clock()
    const ends = this.eyeOverride && Number.isFinite(this.eyeOverrideUntil) ? this.eyeOverrideUntil : null
    // Nothing blinks under reduced motion, but an emote's eyes still have to end.
    if (this.reduced) return ends == null ? null : Math.max(0, ends - now)
    const at = ends == null ? this.nextBlink : Math.min(this.nextBlink, ends)
    return Math.max(0, at - now)
  }

  update(dt) {
    const now = this.clock()
    this.runDue(now)
    this.stepTweens(now)

    const t = now - this.t0
    let ty = this.lookX * 0.62
    let tp = this.lookY * 0.5
    if (this.cfg.look) {
      ty = ty * 0.35 + this.cfg.look[0] * 0.55
      tp = tp * 0.3 + this.cfg.look[1] * 0.5
    }
    if (this.cfg.scans) {
      ty = Math.sin(t * 2.6) * 0.6
      tp = -0.06
    }
    if (this.state === 'asleep') { ty = 0; tp = -0.14 }
    if (this.state === 'dizzy') ty = Math.sin(t * 9) * 0.25

    // Minis never follow the pointer: they wander.
    if (this.isMini && !this.cfg.look && !this.cfg.scans && this.state !== 'asleep' && this.state !== 'dizzy') {
      if (now > this.miniLookNext) {
        this.miniLook = { x: -0.88 + this.random() * 1.76, y: -0.55 + this.random() }
        this.miniLookNext = now + 0.5 + this.random() * 1.5
      }
      ty = this.miniLook.x * 0.62
      tp = this.miniLook.y * 0.5
    }

    if (this.reduced) {
      this.tgYaw = 0; this.tgPitch = 0; this.yaw = 0; this.pitch = 0
      this.tgSx = 1; this.tgSy = 1; this.tgEs = 1; this.sx = 1; this.sy = 1; this.es = 1
      this.tgTilt = this.cfg.tilt; this.tilt = this.cfg.tilt; this.oy = 0; this.mix = 1
      this.dancingLevel = 0
      this.moodLayer?.still(this, now)
      if (this.eyeOverride && now > this.eyeOverrideUntil) this.eyeOverride = this.permanentEye
      return
    }

    this.tgYaw = ty
    this.tgPitch = tp * (this.look?.lookRange ?? 1)
    this.tgTilt = this.cfg.tilt
    if (now > this.waveStart && now < this.waveUntil) {
      this.tgTilt = -0.06 + Math.sin(TAU * 1.2 * (now - this.waveStart)) * 0.07
    }

    const bounce = this.cfg.bounces ? -Math.abs(Math.sin(t * 5.2)) * 0.07 : 0
    const kGen = 1 - Math.pow(0.0008, dt)
    if (!this.locks.has('oy')) this.oy += (bounce - this.oy) * kGen

    if (this.cfg.breathes) {
      const amp = this.isMini ? 0.07 : 0.035
      this.tgSy = 1 + Math.sin(t * 1.8) * amp
      this.tgSx = 1 - Math.sin(t * 1.8) * amp * 0.57
    } else if (this.isMini) {
      this.tgSy = 1 + Math.sin(t * 2.2) * 0.04
      this.tgSx = 1 - Math.sin(t * 2.2) * 0.02
    } else {
      this.tgSy = 1
      this.tgSx = 1
    }

    if (this.isMini && now > this.miniNextBehavior) this.miniBehavior(now)

    this.moodLayer?.step(this, dt, now)

    const kLook = 1 - Math.pow(0.0025, dt)
    if (!this.locks.has('yaw')) this.yaw += (this.tgYaw - this.yaw) * kLook
    if (!this.locks.has('pitch')) this.pitch += (this.tgPitch - this.pitch) * kLook
    if (!this.locks.has('tilt')) this.tilt += (this.tgTilt - this.tilt) * kGen
    if (!this.locks.has('sy')) this.sy += (this.tgSy - this.sy) * kGen
    if (!this.locks.has('sx')) this.sx += (this.tgSx - this.sx) * kGen
    if (!this.locks.has('es')) this.es += (this.tgEs - this.es) * kGen
    this.mix += (1 - this.mix) * (1 - Math.pow(0.002, dt))

    if (now >= this.nextBlink) {
      if (this.state !== 'asleep' && this.state !== 'dizzy') {
        this.blink()
        if (this.random() < BLINK_DOUBLE) this.after(230, () => this.blink())
      }
      this.nextBlink = now + BLINK_EVERY[0] + this.random() * (BLINK_EVERY[1] - BLINK_EVERY[0])
    }

    if (this.eyeOverride && now > this.eyeOverrideUntil) {
      this.eyeOverride = this.permanentEye
      if (this.permanentEye) this.eyeOverrideUntil = Number.POSITIVE_INFINITY
    }

    if (now - this.lastAmbient > 1.3) {
      this.lastAmbient = now
      if (this.cfg.zz) this.emit('z', 1)
      if (!this.isMini && this.cfg.sweat && this.random() < 0.5) this.emit('sweat', 1)
    }

    for (const p of this.particles) p.age += dt
    this.particles = this.particles.filter((p) => p.age < p.life)

    // The slot's spring: period 0.25 s, damping 0.6.
    const omega = TAU / 0.25
    this.slotHVel += (omega * omega * (this.slotHTarget - this.slotH) - 2 * 0.6 * omega * this.slotHVel) * dt
    this.slotH = Math.max(0, this.slotH + this.slotHVel * dt)

    this.dancingLevel = stepDanceLevel(this.dancingLevel, this.isDancing, dt)

    // Soft parts of a look lag behind turns, hops and rolls (stiffness 60, damping 9).
    if (dt > 0) {
      const yawVel = (this.yaw - this.prevYaw) / dt
      const oyVel = (this.oy - this.prevOy) / dt
      // A finished roll snaps from a full turn back to 0: that jump is not motion.
      const dRoll = this.roll - this.prevRoll
      const rollVel = Math.abs(dRoll) > Math.PI ? 0 : dRoll / dt
      const tDx = clamp(-yawVel * 0.35 - this.tilt * 2 + (this.rigidRoll ? rollVel * 0.18 : 0), -1, 1)
      const tDy = clamp(oyVel * 0.5, -1, 1)
      this.physVx += (60 * (tDx - this.physDx) - 9 * this.physVx) * dt
      this.physVy += (60 * (tDy - this.physDy) - 9 * this.physVy) * dt
      this.physDx += this.physVx * dt
      this.physDy += this.physVy * dt
    }
    this.prevYaw = this.yaw
    this.prevOy = this.oy
    this.prevRoll = this.roll
  }

  miniBehavior(now) {
    const r = this.random
    switch (this.permanentEmote) {
      case 'happy':
        if (this.locks.has('oy')) { this.miniNextBehavior = now + 0.4; return }
        this.anim('oy', [[-0.3, 120, Ease.out], [0.03, 200, Ease.inOut], [0, 160, Ease.back]])
        this.anim('sy', [[0.82, 80, Ease.out], [1.18, 130, Ease.out], [0.88, 160, Ease.inOut], [1, 200, Ease.back]])
        this.anim('sx', [[1.15, 80, Ease.out], [0.88, 130, Ease.out], [1.06, 160, Ease.inOut], [1, 200, Ease.back]])
        this.miniNextBehavior = now + 2.2 + r() * 1.2
        break
      case 'annoyed':
        if (this.locks.has('yaw')) { this.miniNextBehavior = now + 0.5; return }
        this.anim('yaw', [
          [-0.65, 50, Ease.out], [0.65, 90, Ease.inOut], [-0.5, 80, Ease.inOut],
          [0.4, 75, Ease.inOut], [-0.2, 70, Ease.inOut], [0, 140, Ease.out],
        ])
        this.miniNextBehavior = now + 3 + r() * 2.5
        break
      case 'wink':
        this.eyeOverride = 'wink'
        this.eyeOverrideUntil = now + 0.55
        this.anim('tilt', [[0.13, 100, Ease.out], [0.13, 320, Ease.lin], [0, 200, Ease.inOut]])
        this.miniNextBehavior = now + 2.2 + r() * 2
        break
      case 'love':
        this.emit('love', 2)
        this.anim('tilt', [[-0.1, 180, Ease.out], [0.1, 340, Ease.inOut], [0, 220, Ease.inOut]])
        this.miniNextBehavior = now + 2.6 + r() * 1.5
        break
      default:
        this.miniNextBehavior = now + 3 + r() * 2
    }
  }

  /** The dance's shift, tilt and squash, applied around the bottom of the body before drawing. */
  applyDance(ctx, width, height, overhang = 0) {
    if (this.dancingLevel <= 0.001) return
    const R = width * 0.3
    const px = width / 2 + this.ox * R
    const py = height / 2 + overhang / 2 + this.oy * R + R * 0.06 + R * 0.88
    const d = danceTransform(this.clock(), this.dancingLevel, R)
    ctx.translate(px + d.dx, py + d.dy)
    ctx.rotate(d.rotate)
    ctx.scale(d.sx, d.sy)
    ctx.translate(-px, -py)
  }
}
