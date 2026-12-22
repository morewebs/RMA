// The view through the Studio window: sky, sun or moon, clouds, rain.

import { MARK_COLORS } from '../../brand-mark.js'
import { parseColor, rgba } from '../../companion/palette.js'

const WHITE = [255, 255, 255]
const BLUE = parseColor(MARK_COLORS.blue)
const SUN = parseColor(MARK_COLORS.yellow)
const CLOUD_SPEEDS = [7, 4.5, 5.5]
const RAIN = { rain: 32, storm: 46 }

// The same "random" place for the same index, every frame.
const scatter = (i, salt) => {
  const n = Math.sin((i + 1) * salt) * 43758.5453
  return n - Math.floor(n)
}

/** A flash of 0.12 s every 5 s of a storm. */
export const lightning = (weather, time) => weather === 'storm' && time % 5 < 0.12

function disc(ctx, x, y, r, fill) {
  ctx.beginPath()
  ctx.arc(x, y, r, 0, Math.PI * 2)
  ctx.fillStyle = fill
  ctx.fill()
}

export function paintSky(ctx, { x, y, w, h, weather = 'clear', night = false, time = 0 }) {
  ctx.save()
  ctx.beginPath()
  ctx.rect(x, y, w, h)
  ctx.clip()
  const grey = weather === 'rain' || weather === 'storm' || weather === 'cloudy'
  const g = ctx.createLinearGradient(0, y, 0, y + h)
  g.addColorStop(0, rgba(night ? [14, 18, 36] : grey ? [58, 64, 76] : [62, 98, 160]))
  g.addColorStop(1, rgba(night ? [28, 34, 62] : grey ? [86, 92, 104] : [128, 170, 220]))
  ctx.fillStyle = g
  ctx.fillRect(x, y, w, h)

  const fair = weather === 'sun' || weather === 'clear'
  if (night && fair) {
    for (let i = 0; i < 16; i++) {
      const twinkle = 0.35 + 0.65 * Math.abs(Math.sin(time * 1.4 + i * 1.9))
      disc(ctx, x + scatter(i, 12.9898) * w, y + scatter(i, 78.233) * h * 0.7, 2, rgba(WHITE, twinkle))
    }
    disc(ctx, x + w * 0.74, y + h * 0.24, 24, rgba([232, 234, 242]))
    disc(ctx, x + w * 0.74 + 11, y + h * 0.24 - 6, 21, rgba([18, 23, 44]))
  } else if (!night && fair) {
    const glow = 0.18 + 0.08 * Math.sin(time * 1.2)
    disc(ctx, x + w * 0.74, y + h * 0.26, 46, rgba(SUN, glow))
    disc(ctx, x + w * 0.74, y + h * 0.26, 26, rgba(SUN))
  }

  CLOUD_SPEEDS.forEach((speed, i) => {
    if (!grey && i > (weather === 'clear' ? 0 : 1)) return
    const span = w + 120
    const cx = x - 60 + ((scatter(i, 4.1) * span + time * speed) % span)
    const cy = y + h * (0.18 + i * 0.16)
    const fill = rgba(night ? BLUE : WHITE, night ? 0.16 : grey ? 0.34 : 0.55)
    disc(ctx, cx, cy, 20, fill)
    disc(ctx, cx + 24, cy - 8, 26, fill)
    disc(ctx, cx + 50, cy + 2, 18, fill)
  })

  const drops = RAIN[weather] ?? 0
  const wind = weather === 'storm' ? 0.35 : 0.12
  ctx.strokeStyle = rgba([190, 210, 240], 0.6)
  ctx.lineWidth = 2
  for (let i = 0; i < drops; i++) {
    const fall = (scatter(i, 3.7) + time * (weather === 'storm' ? 1.7 : 1.2)) % 1
    const dx = x + ((scatter(i, 9.3) * w + fall * h * wind) % w)
    const dy = y + fall * h
    ctx.beginPath()
    ctx.moveTo(dx, dy)
    ctx.lineTo(dx + 14 * wind, dy + 14)
    ctx.stroke()
  }
  if (lightning(weather, time)) {
    ctx.fillStyle = rgba(WHITE, 0.55)
    ctx.fillRect(x, y, w, h)
  }
  ctx.restore()
}
