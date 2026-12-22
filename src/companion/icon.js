// A still companion wearing a look, for a tile.

import { drawCompanion } from './draw.js'
import { CompanionEngine } from './engine.js'
import { livePalette } from './palette.js'

// The drawing is narrower than its tile, which leaves room for a tall hat.
export const ICON_BODY = 0.74

export function drawLookIcon(canvas, size, look, dpr = Math.min(2, globalThis.devicePixelRatio || 1)) {
  const ctx = canvas.getContext('2d')
  if (!ctx) return
  canvas.width = Math.round(size * dpr)
  canvas.height = Math.round(size * dpr)
  const engine = new CompanionEngine({ clock: () => 0, random: () => 0.5 })
  engine.setReduced(true)
  engine.setLook(look, false)
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0)
  ctx.clearRect(0, 0, size, size)
  const width = size * ICON_BODY
  ctx.save()
  ctx.translate((size - width) / 2, 0)
  drawCompanion(ctx, engine, { width, height: size, overhang: size * 0.3, palette: livePalette(), time: 0 })
  ctx.restore()
}
