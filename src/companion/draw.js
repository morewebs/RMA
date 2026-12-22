// Draws one frame of the companion into a 2D context: the mark's five arcs as
// a ring around a dark core, the BotFace eye strokes on it, the three dots as
// the badge. Pure over the context, so a recording one can check it.
//
// Parts of the eye projection and particles are adapted from MIT-licensed code,
// see THIRD-PARTY_NOTICES.md.

import { ARC_SPANS, DOT_ANGLES, MARK_COLORS, STROKE_RATIO } from '../brand-mark.js'
import { clamp, lerp } from './eases.js'
import { drawLook } from './looks/draw.js'
import { glowAlpha, mixColor, parseColor, rgba } from './palette.js'

const TAU = Math.PI * 2
const EYE_W = 0.25
const EYE_H = 0.27
const EYE_SPACING = 0.37
const EYE_PITCH = -0.12
const SLANT = Math.atan(1 / 4)
const FONT = "Inter, 'Segoe UI', system-ui, sans-serif"
const Z_FONT_PX = 32
export const CORE_RATIO = 0.86
export const BADGE_OFFSET = 0.72

/** A point of the ring at angle `a`, on its way from a circle to a box. */
export function ringPoint(a, R, morph) {
  const ca = Math.cos(a)
  const sa = Math.sin(a)
  const x = ca * R
  const y = sa * R
  if (morph < 0.005) return [x, y]
  const [bx, by] = boxPoint(ca, sa, R, R * 0.94, R * 0.42)
  return [lerp(x, bx, morph), lerp(y, by, morph)]
}

// Where a ray from the centre leaves a rounded box of half size W x H.
function boxPoint(ca, sa, W, H, r) {
  const kx = ca >= 0 ? 1 : -1
  const ky = sa >= 0 ? 1 : -1
  const cx = kx * (W - r)
  const cy = ky * (H - r)
  const dot = ca * cx + sa * cy
  const disc = dot * dot - (cx * cx + cy * cy - r * r)
  if (disc >= 0) {
    const t = dot + Math.sqrt(disc)
    if (t > 1e-6 && Math.abs(ca * t) >= W - r - 1e-6 && Math.abs(sa * t) >= H - r - 1e-6) return [ca * t, sa * t]
  }
  if (Math.abs(sa) > 1e-6) {
    const t = (ky * H) / sa
    if (t > 1e-6 && Math.abs(ca * t) <= W - r + 1e-6) return [ca * t, ky * H]
  }
  if (Math.abs(ca) > 1e-6) {
    const t = (kx * W) / ca
    if (t > 1e-6 && Math.abs(sa * t) <= H - r + 1e-6) return [kx * W, sa * t]
  }
  return [kx * W, ky * H]
}

function roundRect(ctx, x, y, w, h, radius) {
  const r = Math.max(0, Math.min(radius, w / 2, h / 2))
  ctx.beginPath()
  ctx.moveTo(x + r, y)
  ctx.arcTo(x + w, y, x + w, y + h, r)
  ctx.arcTo(x + w, y + h, x, y + h, r)
  ctx.arcTo(x, y + h, x, y, r)
  ctx.arcTo(x, y, x + w, y, r)
  ctx.closePath()
}

function disc(ctx, x, y, r, fill) {
  ctx.beginPath()
  ctx.arc(x, y, Math.max(0, r), 0, TAU)
  ctx.fillStyle = fill
  ctx.fill()
}

function spark(ctx, outer, inner, points = 4) {
  ctx.beginPath()
  for (let i = 0; i < points * 2; i++) {
    const r = i % 2 ? inner : outer
    const a = -Math.PI / 2 + (i * Math.PI) / points
    ctx.lineTo(Math.cos(a) * r, Math.sin(a) * r)
  }
  ctx.closePath()
  ctx.fill()
}

// The state's colour, walking from the previous one; null is the mark's own.
function stateColor(engine, palette, own) {
  const from = palette.state(engine.colorFrom) ?? own
  const to = palette.state(engine.colorTo) ?? own
  return mixColor(from, to, clamp(engine.mix, 0, 1))
}

function arcColor(engine, palette, own, flat) {
  if (flat) return flat
  const mixed = stateColor(engine, palette, own)
  // Back at idle the state colour fades out with the walk, not with the tint.
  const amount = engine.colorTo === 'idle' ? (1 - clamp(engine.mix, 0, 1)) * 0.65 : engine.tint * 0.9
  return mixColor(own, mixed, amount * (1 - engine.morph))
}

function strokeArc(ctx, from, to, R, morph) {
  const end = to < from ? to + TAU : to
  ctx.beginPath()
  for (let i = 0; i <= 12; i++) {
    const [x, y] = ringPoint(from + ((end - from) * i) / 12, R, morph)
    if (i === 0) ctx.moveTo(x, y)
    else ctx.lineTo(x, y)
  }
  ctx.stroke()
}

function drawRing(ctx, engine, R, palette, flat, time) {
  const glow = engine.isMini ? 0 : glowAlpha(engine.state)
  const halo = !engine.isMini && engine.look?.glow ? parseColor(engine.look.glow) : null
  const waving = engine.wave > 0.01
  ctx.lineCap = 'round'
  ctx.lineWidth = R * STROKE_RATIO
  ARC_SPANS.forEach(([hex, from, to], i) => {
    const color = arcColor(engine, palette, parseColor(hex), flat)
    ctx.strokeStyle = rgba(color)
    ctx.shadowColor = rgba(halo ?? color, glow)
    ctx.shadowBlur = glow ? R * 0.35 : 0
    ctx.save()
    // The wave: the first arc lifts off the ring and rocks.
    if (i === 0 && waving) {
      const since = Math.max(0, time - engine.waveStart)
      const [mx, my] = ringPoint((from + to) / 2, R, 0)
      const lift = engine.wave * R * 0.3
      ctx.translate(mx + lift * 0.7, my - lift)
      ctx.rotate((-0.5 + Math.sin(13 * since) * 0.35) * engine.wave)
      ctx.translate(-mx, -my)
    }
    strokeArc(ctx, from, to, R, engine.morph)
    ctx.restore()
  })
  ctx.shadowBlur = 0
}

function drawCore(ctx, engine, R, palette) {
  const core = R * CORE_RATIO
  ctx.beginPath()
  for (let i = 0; i <= 48; i++) {
    const [x, y] = ringPoint((i / 48) * TAU, core, engine.morph)
    if (i === 0) ctx.moveTo(x, y)
    else ctx.lineTo(x, y)
  }
  ctx.closePath()
  ctx.fillStyle = palette.core
  ctx.fill()
  // A look may recolour the body; the colour comes and goes with it.
  if (!engine.isMini && engine.look?.body) {
    const g = ctx.createLinearGradient(core * 0.7, -core * 0.85, -core * 0.8, core * 0.9)
    g.addColorStop(0, engine.look.body[0])
    g.addColorStop(1, engine.look.body[1])
    ctx.save()
    ctx.globalAlpha = clamp(engine.lookPresence, 0, 1)
    ctx.fillStyle = g
    ctx.fill()
    ctx.restore()
  }
  ctx.strokeStyle = palette.rim
  ctx.lineWidth = 1
  ctx.stroke()
}

function drawBlush(ctx, engine, R) {
  const amount = Math.max(engine.blush, engine.tint * 0.5) * (1 - engine.morph)
  if (amount <= 0.01 || engine.isMini) return
  const core = R * CORE_RATIO
  const shift = Math.sin(engine.yaw) * core * 0.6
  const color = rgba(parseColor(MARK_COLORS.magenta), 0.5 * amount)
  for (const side of [-1, 1]) {
    ctx.beginPath()
    ctx.ellipse(side * core * 0.52 + shift, core * 0.34, R * 0.14, R * 0.08, 0, 0, TAU)
    ctx.fillStyle = color
    ctx.fill()
  }
}

/** Which eyes are drawn now. */
export function eyeShape(engine) {
  let shape = engine.eyeOverride ?? engine.cfg.eye
  if (engine.isDancing && engine.dancingLevel > 0.15 && !engine.isMini
    && (engine.state === 'idle' || engine.state === 'finished')) shape = 'happy'
  if (engine.morph > 0.5) {
    if (engine.isChewing) shape = 'happy'
    else if (engine.slotHTarget > 0.05 || engine.slotH > 0.1) shape = 'cup'
  }
  return shape
}

function stroke(ctx, x1, y1, x2, y2, width) {
  ctx.lineWidth = width
  ctx.beginPath()
  ctx.moveTo(x1, y1)
  ctx.lineTo(x2, y2)
  ctx.stroke()
}

function drawEye(ctx, shape, w, h, side, engine, palette, time) {
  const length = Math.max(0.01, h * 1.2 * engine.open - w * 0.3)
  const openStroke = (width, long) => {
    ctx.save()
    ctx.rotate(-SLANT)
    stroke(ctx, 0, -long / 2, 0, long / 2, width)
    ctx.restore()
  }
  const arc = (y, radius, from, to, width) => {
    ctx.lineWidth = width
    ctx.beginPath()
    ctx.arc(0, y, radius, from, to)
    ctx.stroke()
  }
  switch (shape) {
    case 'open': openStroke(w * 0.66, length); break
    case 'wide': openStroke(w * 0.78, length * 1.2); break
    case 'dot': disc(ctx, 0, 0, w * 0.45, palette.ink); break
    case 'line':
      ctx.save()
      ctx.rotate(-side * 0.2)
      stroke(ctx, -w * 0.6, 0, w * 0.6, 0, w * 0.42)
      ctx.restore()
      break
    case 'flat': stroke(ctx, -w * 0.55, 0, w * 0.55, 0, w * 0.4); break
    case 'happy': arc(h * 0.18, w * 0.75, Math.PI * 1.12, Math.PI * 1.88, w * 0.46); break
    case 'closed': arc(h * 0.05, w * 0.5, Math.PI / 9, (Math.PI * 8) / 9, w * 0.32); break
    case 'spiral':
      ctx.lineWidth = w * 0.22
      ctx.beginPath()
      for (let a = 0; a < 4.4 * Math.PI; a += 0.2) {
        const r = w * 0.06 + a * w * 0.058
        const turn = a + time * 9 * side
        if (a === 0) ctx.moveTo(Math.cos(turn) * r, Math.sin(turn) * r)
        else ctx.lineTo(Math.cos(turn) * r, Math.sin(turn) * r)
      }
      ctx.stroke()
      break
    case 'love':
      ctx.save()
      ctx.strokeStyle = MARK_COLORS.magenta
      arc(h * 0.18, w * 0.75, Math.PI * 1.12, Math.PI * 1.88, w * 0.55)
      ctx.restore()
      break
    case 'spark':
      ctx.save()
      ctx.rotate(time * 1.5 * side)
      ctx.fillStyle = rgba(palette.state('approval'))
      spark(ctx, w * 1.05, w * 0.34)
      ctx.restore()
      break
    case 'tired':
      stroke(ctx, 0, h * 0.06, 0, h * 0.26, w * 0.66)
      stroke(ctx, -w * 0.55, -h * 0.06, w * 0.55, -h * 0.06, w * 0.22)
      break
    case 'wink':
      if (side < 0) openStroke(w * 0.66, length)
      else arc(h * 0.18, w * 0.75, Math.PI * 1.12, Math.PI * 1.88, w * 0.46)
      break
    case 'cup': {
      const tall = Math.max(h * engine.open, w * 0.3)
      const r = Math.min(w / 2, tall / 2)
      ctx.beginPath()
      ctx.moveTo(-w / 2, -tall / 2)
      ctx.lineTo(w / 2, -tall / 2)
      ctx.lineTo(w / 2, tall / 2 - r)
      ctx.quadraticCurveTo(w / 2, tall / 2, w / 2 - r, tall / 2)
      ctx.lineTo(-w / 2 + r, tall / 2)
      ctx.quadraticCurveTo(-w / 2, tall / 2, -w / 2, tall / 2 - r)
      ctx.closePath()
      ctx.fill()
      break
    }
  }
}

/** Where each eye sits on the core, or null when it has turned out of sight. */
export function eyePlace(engine, side, R) {
  const core = R * CORE_RATIO
  const yaw = side * EYE_SPACING + engine.yaw
  // With a look on, the whole figure turns: the eyes must not roll again.
  let pitch = EYE_PITCH + engine.pitch + (engine.rigidRoll ? 0 : engine.roll)
  pitch = ((((pitch + Math.PI) % TAU) + TAU) % TAU) - Math.PI
  const cp = Math.cos(pitch)
  if (Math.cos(yaw) * cp <= 0.04) return null
  return {
    x: Math.sin(yaw) * cp * core,
    y: -Math.sin(pitch) * core + (engine.morph > 0 ? core * 0.14 * engine.morph : 0),
    fx: lerp(Math.max(0.18, Math.cos(yaw)), 1, engine.morph * 0.7),
    fy: lerp(Math.max(0.18, cp), 1, engine.morph * 0.7),
  }
}

function drawEyes(ctx, engine, R, palette, time) {
  const shape = eyeShape(engine)
  const grow = engine.es * (engine.isMini ? 1.9 : 1)
  ctx.lineCap = 'round'
  for (const side of [-1, 1]) {
    const at = eyePlace(engine, side, R)
    if (!at) continue
    ctx.save()
    ctx.translate(at.x, at.y)
    ctx.scale(at.fx, at.fy)
    ctx.fillStyle = palette.ink
    ctx.strokeStyle = palette.ink
    drawEye(ctx, shape, R * EYE_W * grow, R * EYE_H * grow, side, engine, palette, time)
    ctx.restore()
  }
}

// The slot a dropped file goes into, cut into the top of the box.
function drawSlot(ctx, engine, R, palette) {
  const m = engine.morph
  const width = R * 1.8 * m
  const height = engine.slotH * R * m
  const top = -R * (0.88 + 0.06 * m) + R * 0.08 * m
  if (height > 0.8) {
    roundRect(ctx, -width / 2, top, width, height, Math.min(width / 2, height / 2))
    ctx.fillStyle = palette.canvas
    ctx.fill()
    ctx.strokeStyle = palette.rim
    ctx.lineWidth = 1
    ctx.stroke()
  }
}

/** The badge, or the mark's own three dots while there is none. */
function drawBadge(ctx, engine, R, cx, cy, palette, time) {
  if (engine.morph >= 0.25) return
  const badge = engine.badge
  if (!badge) {
    if (engine.isMini) return
    for (const [hex, a] of DOT_ANGLES) {
      disc(ctx, cx + Math.cos(a) * R * engine.sx, cy + Math.sin(a) * R * engine.sy, R * STROKE_RATIO * 0.5, hex)
    }
    return
  }
  if (engine.badgeS <= 0.01) return
  const color = rgba(palette.state(badge.state) ?? palette.state('running'))
  const scale = engine.badgeS * (engine.isMini ? 1.25 : 1)
  if (badge.kind === 'dots' && !engine.isMini) {
    DOT_ANGLES.forEach(([, a], i) => {
      const phase = (((time * 2.4 - i * 0.22) % 1) + 1) % 1
      const r = R * STROKE_RATIO * 0.5 * (1 + 0.4 * Math.max(0, Math.sin(phase * TAU)))
      disc(ctx, cx + Math.cos(a) * R, cy + Math.sin(a) * R, r * scale, color)
    })
    return
  }
  ctx.save()
  ctx.translate(cx - R * BADGE_OFFSET * engine.sx, cy - R * BADGE_OFFSET * engine.sy)
  ctx.scale(scale, scale)
  if (badge.kind === 'dots') {
    disc(ctx, 0, 0, R * 0.22 * (1 + 0.25 * Math.sin(((time * 2.4) % 1) * TAU)), color)
  } else if (badge.kind === 'dot') {
    disc(ctx, 0, 0, R * 0.2, palette.canvas)
    disc(ctx, 0, 0, R * 0.135, color)
  } else {
    disc(ctx, 0, 0, R * 0.3, palette.canvas)
    disc(ctx, 0, 0, R * 0.23, color)
    if (!engine.isMini) {
      if (badge.kind === 'arrow') {
        const a = R * 0.12
        ctx.strokeStyle = palette.ink
        ctx.lineWidth = R * 0.055
        ctx.lineCap = 'round'
        ctx.lineJoin = 'round'
        ctx.beginPath()
        ctx.moveTo(0, a)
        ctx.lineTo(0, -a)
        ctx.moveTo(-a * 0.8, -a * 0.2)
        ctx.lineTo(0, -a)
        ctx.lineTo(a * 0.8, -a * 0.2)
        ctx.stroke()
      } else {
        ctx.fillStyle = palette.canvas
        ctx.font = `900 ${R * 0.32}px ${FONT}`
        ctx.textAlign = 'center'
        ctx.textBaseline = 'middle'
        ctx.fillText(badge.kind === 'bang' ? '!' : '?', 0, R * 0.02)
      }
    }
  }
  ctx.restore()
}

function drawParticles(ctx, engine, R, cx, cy, palette) {
  for (const p of engine.particles) {
    if (p.age <= 0) continue
    const k = p.age / p.life
    const size = R * p.size * (1 + k * 0.4)
    ctx.save()
    ctx.translate(cx + (p.x + p.vx * p.age) * R * 1.3, cy + (p.y + p.vy * p.age) * R * 1.3)
    ctx.globalAlpha = clamp(k < 0.2 ? k / 0.2 : 1 - (k - 0.2) / 0.8, 0, 1)
    if (p.type === 'love') {
      // The mark's three dots, rising.
      DOT_ANGLES.forEach(([hex], i) => {
        disc(ctx, (i - 1) * size * 0.8, i === 1 ? -size * 0.4 : 0, size * 0.34, hex)
      })
    } else if (p.type === 'star') {
      ctx.rotate(p.rot + p.age * 2)
      ctx.fillStyle = rgba(palette.state('approval'))
      spark(ctx, size, size * 0.3)
    } else if (p.type === 'spark') {
      ctx.rotate(p.rot)
      ctx.fillStyle = palette.ink
      spark(ctx, size * 0.8, size * 0.18)
    } else if (p.type === 'sweat') {
      ctx.fillStyle = MARK_COLORS.cyan
      ctx.beginPath()
      ctx.moveTo(0, -size)
      ctx.quadraticCurveTo(size * 0.8, size * 0.2, 0, size * 0.6)
      ctx.quadraticCurveTo(-size * 0.8, size * 0.2, 0, -size)
      ctx.fill()
    } else if (p.type === 'z') {
      // One font size, scaled: a z grows as it rises, and a new size at every
      // frame would be a new font to resolve each time.
      const scale = (size * 1.9) / Z_FONT_PX
      ctx.fillStyle = palette.ink
      ctx.font = `700 ${Z_FONT_PX}px ${FONT}`
      ctx.textAlign = 'center'
      ctx.textBaseline = 'middle'
      ctx.scale(scale, scale)
      ctx.fillText('z', 0, 0)
    }
    ctx.restore()
  }
}

/**
 * One frame in a box of `width` x `height` CSS pixels (the DPR transform is the
 * caller's). The body's radius is 0.3 of the width; `overhang` is the extra
 * height above it for particles. `body` recolours the ring flat (a mini, a
 * look).
 */
export function drawCompanion(ctx, engine, { width, height, overhang = 0, palette, body = null, time = engine.clock() }) {
  const R = width * 0.3
  const hop = engine.moodLayer?.offset
  const cx = width / 2 + (engine.ox + (hop?.x ?? 0)) * R
  const cy = height / 2 + overhang / 2 + (engine.oy + (hop?.y ?? 0)) * R + R * 0.06
  const flat = body ? parseColor(body) : null

  ctx.save()
  // With a look on, a roll turns the whole figure as one piece.
  if (engine.rigidRoll && Math.abs(engine.roll) > 0.001) {
    ctx.translate(cx, cy)
    ctx.rotate(engine.roll)
    ctx.translate(-cx, -cy)
  }
  ctx.translate(cx, cy)
  if (engine.tilt !== 0) ctx.rotate(engine.tilt)
  ctx.scale(engine.sx, engine.sy)

  // Minis never wear a look.
  const look = engine.isMini ? null : engine.look
  const head = { R, yaw: engine.yaw, pitch: engine.pitch, physDx: engine.physDx, physDy: engine.physDy }
  const worn = { presence: engine.lookPresence, morph: engine.morph }

  drawLook(ctx, look, head, worn, 'behind')
  drawCore(ctx, engine, R, palette)
  drawRing(ctx, engine, R, palette, flat, time)
  drawBlush(ctx, engine, R)
  engine.moodLayer?.drawBody(ctx, engine, { R, core: R * CORE_RATIO, palette })
  drawLook(ctx, look, head, worn, 'body')
  drawEyes(ctx, engine, R, palette, time)
  if (engine.morph > 0.05) drawSlot(ctx, engine, R, palette)
  drawLook(ctx, look, head, worn, 'front')
  ctx.restore()

  drawBadge(ctx, engine, R, cx, cy, palette, time)
  engine.moodLayer?.draw(ctx, engine, { R, cx, cy, palette })
  drawParticles(ctx, engine, R, cx, cy, palette)
}
