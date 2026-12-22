// A still companion wearing a look, for a tile.

import { drawCompanion } from './draw.js'
import { CompanionEngine } from './engine.js'
import { livePalette } from './palette.js'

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
  drawCompanion(ctx, engine, { width: size * 0.9, height: size, overhang: size * 0.16, palette: livePalette(), time: 0 })
}
