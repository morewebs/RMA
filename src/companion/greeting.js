// The launch greeting: where the companion is at each moment of the 4.6 s it
// takes to drop in, wave, tuck away and settle, on a 640 x 150 card. Pure; the
// island that shows it draws from greetingPose().

import { clamp, Ease, lerp } from './eases.js'

export const GREETING = Object.freeze({
  width: 640, height: 150, pop0: 1.3, pop1: 1.45, content: 2.4, tuck0: 2.45, tuck1: 2.7, badge: 2.72,
  down0: 2.85, down1: 3.45, blink2: 3.7, tint0: 3.85, tint1: 4.15, end: 4.6, autoLeave: 4.9, collapse: 0.34,
})

const BODY = 58
const CENTRE = { x: 320, y: 90 }
const span = (t, a, b) => clamp((t - a) / (b - a), 0, 1)
const bump = (t, a, b) => Math.sin(Math.PI * span(t, a, b))

/** `tc` is when an interrupt began folding the card, or Infinity. */
export function greetingPose(t, tc = Number.POSITIVE_INFINITY) {
  const G = GREETING
  const appear = span(t, 0.2, 0.6)
  const scale = t < 0.2 ? 0 : lerp(0.15, 1, Ease.back(appear))
  const aside = -0.85 * BODY * Ease.inOut(span(t, 0.85, G.content)) * (1 - Ease.inOut(span(t, G.down0, G.down1)))
  const drop = t < 0.6 ? lerp(-0.9, 0.12, Ease.easeIn(appear)) : 0.12 * (1 - Ease.inOut(span(t, 0.6, 0.9)))
  const plunge = 0.36 * bump(t, 1.2, 1.45)
  const sink = 0.3 * Ease.inOut(span(t, G.content, G.tuck1)) * (1 - Ease.inOut(span(t, G.down0, G.down1)))
  const squash = 0.14 * bump(t, 0.55, 0.75) + 0.1 * bump(t, G.pop0, G.pop1)
  const waving = t >= G.pop1 && t < G.tuck0
  const fold = Number.isFinite(tc) ? span(t, tc, tc + G.collapse) : 0
  return {
    scale: scale * (1 - fold),
    x: CENTRE.x + aside,
    y: CENTRE.y + (drop + plunge + sink) * BODY,
    sx: 1 + squash,
    sy: 1 - squash,
    tilt: waving ? -0.06 + Math.sin(2 * Math.PI * 1.2 * (t - G.pop1)) * 0.07 : 0,
    wave: waving ? span(t, G.pop1, G.pop1 + 0.18) * (1 - span(t, G.tuck0 - 0.2, G.tuck0)) : 0,
    eye: waving || (t >= G.blink2 + 0.2 && t < G.end) ? 'happy' : 'open',
    blink: bump(t, G.blink2, G.blink2 + 0.2),
    badge: span(t, G.badge, G.badge + 0.28),
    tint: span(t, G.tint0, G.tint1),
    card: Ease.out(span(t, 0, 0.5)) * (1 - fold),
  }
}

export class Greeting {
  constructor({ clock = () => performance.now() / 1000, cue = () => {}, fade = () => {} } = {}) {
    this.clock = clock
    this.cue = cue
    this.fade = fade
    this.onComplete = null
    this.begun = 0
    this.tc = Number.POSITIVE_INFINITY
    this.done = false
  }

  start() {
    this.begun = this.clock()
    this.tc = Number.POSITIVE_INFINITY
    this.done = false
    this.cue('companion-greeting')
  }

  get elapsed() {
    return this.clock() - this.begun
  }

  /** The pointer came over the card: a fold not yet due is called off. */
  hover() {
    if (this.tc >= GREETING.autoLeave) this.tc = Number.POSITIVE_INFINITY
  }

  interrupt() {
    if (this.done) return
    this.tc = Math.min(this.tc, this.elapsed)
    this.fade('companion-greeting', 0.25)
  }

  /** The view is gone: what is left of the cue fades away. */
  leave() {
    this.fade('companion-greeting', 0.2)
  }

  /** Called every frame; answers the pose and fires onComplete once. */
  step() {
    const t = this.elapsed
    const over = Number.isFinite(this.tc)
      ? t >= this.tc + GREETING.collapse - 1e-9
      : t >= GREETING.end + 0.05 - 1e-9
    if (over && !this.done) {
      this.done = true
      this.onComplete?.()
    }
    return greetingPose(t, this.tc)
  }
}
