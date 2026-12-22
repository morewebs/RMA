// Draws one layer of a look around the head, in body space (the origin is the
// body's centre).

import { Ease } from '../eases.js'
import { MAX_REPEAT, num } from './format.js'

const TAU = Math.PI * 2
// Below this radius the companion is a dot and is not dressed.
export const MIN_R = 5
// Where the eyes rest, and how far in from the ring they sit (../draw.js).
const EYE_REST_PITCH = -0.12
const EYE_DEPTH = 0.86

function headVars(head) {
  const { R, yaw = 0, pitch = 0, physDx = 0, physDy = 0 } = head
  return {
    R, rx: R, ry: R, yaw, pitch, physDx, physDy,
    xs: Math.cos(yaw), // foreshortening as the head turns
    xShift: Math.sin(yaw) * R * 0.28, // a hat follows the turn
    dir: yaw >= 0 ? 1 : -1,
  }
}

function fillStyle(ctx, fill, env) {
  if (typeof fill === 'string') return fill
  const g = ctx.createLinearGradient(num(fill.from[0], env), num(fill.from[1], env), num(fill.to[0], env), num(fill.to[1], env))
  g.addColorStop(0, fill.gradient[0])
  g.addColorStop(1, fill.gradient[1])
  return g
}

function trace(ctx, points) {
  points.forEach(([x, y], i) => {
    if (i === 0) ctx.moveTo(x, y)
    else ctx.lineTo(x, y)
  })
  ctx.closePath()
}

function path(ctx, shape, env) {
  const value = (key, fallback) => num(shape[key], env, fallback)
  ctx.beginPath()
  switch (shape.type) {
    case 'rect': {
      const [x, y, w, h] = [value('x'), value('y'), value('w'), value('h')]
      const r = Math.max(0, value('r'))
      if (r > 0 && typeof ctx.roundRect === 'function') ctx.roundRect(x, y, w, h, r)
      else ctx.rect(x, y, w, h)
      break
    }
    case 'ellipse': {
      const [x, y, w, h] = [value('x'), value('y'), value('w'), value('h')]
      ctx.ellipse(x + w / 2, y + h / 2, Math.abs(w / 2), Math.abs(h / 2), 0, 0, TAU)
      break
    }
    case 'dome': {
      const [cx, cy, r, base] = [value('cx'), value('cy'), value('r'), value('base')]
      ctx.arc(cx, cy, Math.abs(r), Math.PI, 0, false)
      ctx.lineTo(cx + r, base)
      ctx.lineTo(cx - r, base)
      ctx.closePath()
      break
    }
    case 'heart': {
      const [x, y, s] = [value('x'), value('y'), value('size')]
      ctx.moveTo(x, y + s * 0.38)
      ctx.bezierCurveTo(x - s * 1.05, y - s * 0.15, x - s * 0.5, y - s * 0.95, x, y - s * 0.38)
      ctx.bezierCurveTo(x + s * 0.5, y - s * 0.95, x + s * 1.05, y - s * 0.15, x, y + s * 0.38)
      ctx.closePath()
      break
    }
    case 'band': {
      const steps = shape.steps ?? 24
      const [from, to] = [value('from', -1), value('to', 1)]
      const at = (i) => ({ ...env, u: from + ((to - from) * i) / steps })
      const top = []
      const bottom = []
      for (let i = 0; i <= steps; i++) {
        const e = at(i)
        const x = num(shape.x, e)
        top.push([x, num(shape.top, e)])
        bottom.unshift([x, num(shape.bottom, e)])
      }
      trace(ctx, [...top, ...bottom])
      break
    }
    case 'meridian': {
      const lon = value('lon')
      if (Math.cos(lon + env.yaw) < -0.05) break // round the back
      const w = Math.abs(value('width', 0.1))
      const [from, to] = [value('from', -0.97), value('to', 0.97)]
      const steps = shape.steps ?? 16
      const edge = (a, v) => {
        const th = Math.max(-Math.PI / 2, Math.min(Math.PI / 2, a + env.yaw))
        return [env.R * Math.sqrt(Math.max(0, 1 - Math.min(1, Math.abs(v)) ** 2)) * Math.sin(th), env.R * v]
      }
      const near = []
      const far = []
      for (let i = 0; i <= steps; i++) {
        const v = from + ((to - from) * i) / steps
        near.push(edge(lon - w, v))
        far.unshift(edge(lon + w, v))
      }
      trace(ctx, [...near, ...far])
      break
    }
    case 'poly':
      trace(ctx, shape.points.map(([x, y]) => [num(x, env), num(y, env)]))
      break
  }
}

// A feature of the face moves with the eyes when the companion looks up or down.
function followEyes(ctx, env) {
  const pitch = EYE_REST_PITCH + env.pitch
  ctx.translate(0, -env.R * EYE_DEPTH * (Math.sin(pitch) - Math.sin(EYE_REST_PITCH)))
  ctx.scale(Math.max(0.18, Math.cos(pitch)) / Math.cos(EYE_REST_PITCH), 1)
}

function drawShapes(ctx, shapes, env, layer, lookLayer) {
  for (const shape of shapes) {
    if (shape.type === 'repeat') {
      const count = Math.max(0, Math.min(MAX_REPEAT, Math.floor(num(shape.count, env))))
      for (let i = 0; i < count; i++) {
        if (shape.every && i % shape.every !== 0) continue
        const inner = { ...env, [shape.as]: i }
        for (const [name, value] of shape.vars) inner[name] = num(value, inner)
        drawShapes(ctx, shape.shapes, inner, layer, lookLayer)
      }
      continue
    }
    if ((shape.layer ?? lookLayer) !== layer) continue
    if (shape.when !== undefined && num(shape.when, env, 0) <= 0) continue
    ctx.save()
    if (layer === 'body' || shape.clip) {
      ctx.beginPath()
      ctx.arc(0, 0, env.R, 0, TAU)
      ctx.clip()
    }
    if (shape.follow) followEyes(ctx, env)
    path(ctx, shape, env)
    if (shape.fill !== undefined) {
      ctx.fillStyle = fillStyle(ctx, shape.fill, env)
      ctx.fill()
    }
    if (shape.stroke !== undefined) {
      ctx.strokeStyle = shape.stroke
      ctx.lineWidth = num(shape.lineWidth, env, 1)
      ctx.lineCap = 'round'
      ctx.stroke()
    }
    ctx.restore()
  }
}

export function drawLook(ctx, look, head, { presence = 1, morph = 0 } = {}, layer) {
  if (!look || head.R < MIN_R) return
  const alpha = (1 - Math.min(1, Math.max(0, (morph - 0.3) / 0.2))) * Math.min(1, presence * 2.5)
  if (alpha <= 0.005) return
  const env = headVars(head)
  ctx.save()
  if (look.kind === 'hat') {
    // Hats drop onto the head; face things only fade in.
    const landed = Ease.back(presence)
    ctx.translate(0, -(1 - landed) * head.R)
    ctx.scale(0.85 + 0.15 * landed, 0.85 + 0.15 * landed)
  } else if (layer !== 'body') {
    ctx.translate(0, (1 - presence) * 0.25 * head.R)
  }
  ctx.globalAlpha *= alpha
  try {
    for (const [name, value] of look.vars) env[name] = num(value, env)
    drawShapes(ctx, look.shapes, env, layer, look.layer)
  } catch {
    // A formula that cannot be computed draws nothing rather than throwing every frame.
  }
  ctx.restore()
}
