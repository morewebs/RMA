// The live parts of the Studio, drawn over the still room in its own
// 1344 x 752 space: the sky, the screen, the clock, the plant, the door light,
// the night and the companion.

import { MARK_COLORS } from '../../brand-mark.js'
import { drawCompanion } from '../../companion/draw.js'
import { parseColor, rgba } from '../../companion/palette.js'
import { paintSky } from './sky.js'
import { CODE_EVERY } from './studio.js'

export const SCENE = Object.freeze({ width: 1344, height: 752 })
export const WINDOW = Object.freeze({ x: 90, y: 110, w: 270, h: 240 })
export const SCREEN = Object.freeze({ x: 560, y: 340, w: 210, h: 130 })
export const SPOTS = Object.freeze({ bed: 210, desk: 510, door: 1070 })
export const FLOOR = 612
export const BODY = 118
const CLOCK = { x: 935, y: 170, r: 44 }
const POT = { x: 470, y: 232 }
const LINE_COLORS = [MARK_COLORS.blue, MARK_COLORS.cyan, MARK_COLORS.green, MARK_COLORS.magenta, MARK_COLORS.yellow]

function line(ctx, x1, y1, x2, y2, stroke, width) {
  ctx.strokeStyle = stroke
  ctx.lineWidth = width
  ctx.lineCap = 'round'
  ctx.beginPath()
  ctx.moveTo(x1, y1)
  ctx.lineTo(x2, y2)
  ctx.stroke()
}

function disc(ctx, x, y, r, fill) {
  ctx.beginPath()
  ctx.arc(x, y, r, 0, Math.PI * 2)
  ctx.fillStyle = fill
  ctx.fill()
}

function paintScreen(ctx, typing, time) {
  const { x, y, w } = SCREEN
  if (!typing) {
    // A resting screen: only its cursor, blinking at 1.6 Hz.
    if ((time * 1.6) % 1 < 0.5) {
      ctx.fillStyle = MARK_COLORS.cyan
      ctx.fillRect(x + 16, y + 18, 10, 14)
    }
    return
  }
  const scroll = Math.floor(time / CODE_EVERY)
  const part = (time % CODE_EVERY) / CODE_EVERY
  for (let i = 0; i < 7; i++) {
    const n = scroll + i
    const indent = (n * 7) % 3
    const length = 40 + ((n * 53) % 110)
    ctx.fillStyle = rgba(parseColor(LINE_COLORS[n % LINE_COLORS.length]), 0.85)
    ctx.fillRect(x + 16 + indent * 16, y + 14 + i * 16, Math.min(w - 32 - indent * 16, i === 6 ? length * part : length), 6)
  }
}

function paintClock(ctx, date, palette) {
  const hand = (turns, length, width) => {
    const a = turns * Math.PI * 2 - Math.PI / 2
    line(ctx, CLOCK.x, CLOCK.y, CLOCK.x + Math.cos(a) * length, CLOCK.y + Math.sin(a) * length, palette.ink, width)
  }
  hand(((date.getHours() % 12) + date.getMinutes() / 60) / 12, CLOCK.r * 0.5, 6)
  hand(date.getMinutes() / 60, CLOCK.r * 0.76, 4)
  disc(ctx, CLOCK.x, CLOCK.y, 5, palette.ink)
}

function paintPlant(ctx, stage) {
  const { x, y } = POT
  const green = MARK_COLORS.green
  if (stage === 'seed') return disc(ctx, x, y - 2, 6, MARK_COLORS.yellow)
  const tall = { sprout: 26, leafy: 54, bloom: 70 }[stage]
  line(ctx, x, y, x, y - tall, green, 6)
  const leaves = stage === 'sprout' ? 2 : 6
  for (let i = 0; i < leaves; i++) {
    const side = i % 2 ? 1 : -1
    ctx.beginPath()
    ctx.ellipse(x + side * 13, y - 14 - Math.floor(i / 2) * 18, 13, 6, side * -0.5, 0, Math.PI * 2)
    ctx.fillStyle = green
    ctx.fill()
  }
  if (stage !== 'bloom') return
  for (let i = 0; i < 6; i++) {
    disc(ctx, x + Math.cos(i * 1.047) * 11, y - tall - 6 + Math.sin(i * 1.047) * 11, 8, MARK_COLORS.magenta)
  }
  disc(ctx, x, y - tall - 6, 7, MARK_COLORS.yellow)
}

function tag(ctx, text, x, y, palette) {
  if (!text) return
  ctx.font = "500 22px Inter, 'Segoe UI', system-ui, sans-serif"
  ctx.textAlign = 'center'
  ctx.textBaseline = 'middle'
  ctx.fillStyle = palette.ink
  ctx.fillText(text, x, y)
}

/** `room`: { weather, night, typing, time, date, stage, waiting, coded, streakText, x, lift, engine }. */
export function paintRoom(ctx, room, palette) {
  paintSky(ctx, { ...WINDOW, weather: room.weather, night: room.night, time: room.time })
  // The window's bars go back over the sky.
  line(ctx, WINDOW.x + WINDOW.w / 2, WINDOW.y, WINDOW.x + WINDOW.w / 2, WINDOW.y + WINDOW.h, palette.canvas, 8)
  line(ctx, WINDOW.x, WINDOW.y + WINDOW.h / 2, WINDOW.x + WINDOW.w, WINDOW.y + WINDOW.h / 2, palette.canvas, 8)
  paintScreen(ctx, room.typing, room.time)
  paintClock(ctx, room.date, palette)
  paintPlant(ctx, room.stage)
  disc(ctx, 1190, 214, 13, room.waiting ? rgba(palette.state('approval')) : palette.rim)
  if (room.night) {
    ctx.fillStyle = 'rgba(4, 6, 18, 0.34)'
    ctx.fillRect(0, 0, SCENE.width, SCENE.height)
  }
  tag(ctx, room.coded, CLOCK.x, CLOCK.y + CLOCK.r + 30, palette)
  tag(ctx, room.streakText, POT.x, POT.y + 62, palette)

  const size = BODY / 0.6
  ctx.save()
  ctx.translate(room.x - size / 2, FLOOR - BODY / 2 - size / 2 - room.lift)
  drawCompanion(ctx, room.engine, { width: size, height: size, palette })
  ctx.restore()
}
