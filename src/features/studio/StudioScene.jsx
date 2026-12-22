import { useEffect, useRef } from 'react'
import { ambientLoop } from '../../companion/ambient-loop.js'
import { useCompanionEngine } from '../../companion/CompanionSlot.jsx'
import { reducedMotion, watchReducedMotion } from '../../companion/motion.js'
import { livePalette } from '../../companion/palette.js'
import { t } from '../../i18n/index.js'
import { BODY, paintRoom, SCENE, SCREEN, SPOTS, WINDOW } from './paint.js'
import { isNight, walk } from './studio.js'

const HOP_RATE = 12
const ENGINE_STEP = 1 / 30

// The still room. Classes take their colours from the tokens (studio.css).
function Room() {
  const frames = [430, 520, 610, 700, 790]
  return (
    <svg className="stu-room" viewBox={`0 0 ${SCENE.width} ${SCENE.height}`} aria-hidden="true" focusable="false">
      <rect className="stu-wall" x="0" y="0" width={SCENE.width} height={SCENE.height} />
      <rect className="stu-floor" x="0" y="560" width={SCENE.width} height="192" />
      <rect className="stu-line" x={WINDOW.x - 10} y={WINDOW.y - 10} width={WINDOW.w + 20} height={WINDOW.h + 20} rx="10" />
      <rect className="stu-line" x="420" y="262" width="120" height="10" rx="4" />
      <path className="stu-solid" d="M446 232h48l-8 30h-32z" />
      {frames.map((x) => <rect key={x} className="stu-line" x={x} y="110" width="70" height="90" rx="8" />)}
      <circle className="stu-line" cx="935" cy="170" r="44" />
      <rect className="stu-solid" x={SCREEN.x - 8} y={SCREEN.y - 8} width={SCREEN.w + 16} height={SCREEN.h + 16} rx="12" />
      <rect className="stu-screen" x={SCREEN.x} y={SCREEN.y} width={SCREEN.w} height={SCREEN.h} rx="6" />
      <path className="stu-solid" d="M640 478h50v22h-50z" />
      <rect className="stu-solid" x="520" y="500" width="300" height="18" rx="8" />
      <path className="stu-leg" d="M540 518v82M800 518v82" />
      <rect className="stu-solid" x="90" y="580" width="250" height="44" rx="14" />
      <rect className="stu-raised" x="104" y="562" width="78" height="26" rx="12" />
      <path className="stu-leg" d="M96 540v100M334 596v44" />
      <rect className="stu-solid" x="1120" y="240" width="140" height="330" rx="8" />
      <circle className="stu-raised" cx="1140" cy="410" r="9" />
      <circle className="stu-line" cx="1190" cy="214" r="17" />
    </svg>
  )
}

export default function StudioScene({ where, faceState, typing, waiting, weather, dayNight, stage, coded, streakText }) {
  const canvas = useRef(null)
  const engine = useCompanionEngine()
  const handle = useRef(null)
  const live = useRef({})
  live.current = { where, faceState, typing, waiting, weather, dayNight, stage, coded, streakText }

  useEffect(() => {
    const node = canvas.current
    const ctx = node?.getContext('2d')
    if (!ctx) return undefined
    const palette = livePalette()
    let x = SPOTS[live.current.where]
    let time = 0
    let reduced = reducedMotion()
    const draw = (dt) => {
      const room = live.current
      time += dt
      const step = reduced ? { x: SPOTS[room.where], moving: false } : walk(x, SPOTS[room.where], dt)
      x = step.x
      engine.setState(step.moving ? 'idle' : room.faceState)
      // Short steps keep the springs steady after a slow frame.
      for (let left = dt; left > 0; left -= ENGINE_STEP) engine.update(Math.min(left, ENGINE_STEP))
      const dpr = Math.min(2, window.devicePixelRatio || 1)
      const w = Math.round(node.clientWidth * dpr)
      const h = Math.round(node.clientHeight * dpr)
      if (node.width !== w || node.height !== h) {
        node.width = w
        node.height = h
      }
      ctx.setTransform(1, 0, 0, 1, 0, 0)
      ctx.clearRect(0, 0, w, h)
      ctx.setTransform(w / SCENE.width, 0, 0, h / SCENE.height, 0, 0)
      const date = new Date()
      paintRoom(ctx, {
        ...room,
        time: reduced ? 0.4 : time,
        date,
        night: room.dayNight && isNight(date.getHours()),
        typing: room.typing && !step.moving,
        x,
        lift: step.moving ? Math.abs(Math.sin(time * HOP_RATE)) * BODY * 0.08 : 0,
        engine,
      }, palette)
    }
    const added = ambientLoop().add({ element: node, draw, still: () => reduced })
    handle.current = added
    const stop = watchReducedMotion((value) => {
      reduced = value
      engine.setReduced(value)
      added.wake()
    })
    // A still scene still keeps its clock.
    const minute = setInterval(() => added.wake(), 60_000)
    const resized = typeof ResizeObserver === 'function' ? new ResizeObserver(() => added.wake()) : null
    resized?.observe(node)
    return () => {
      clearInterval(minute)
      resized?.disconnect()
      stop()
      added.remove()
    }
  }, [engine])

  useEffect(() => { handle.current?.wake() }, [where, faceState, typing, waiting, weather, dayNight, stage, coded, streakText])

  return (
    <div className="stu-scene" role="img" aria-label={{
      door: t('The companion waits at the door with a request'),
      desk: t('The companion is at the desk'),
      bed: t('The companion is asleep on the bed'),
    }[where]}
    >
      <Room />
      <canvas ref={canvas} className="stu-live" aria-hidden="true" />
    </div>
  )
}
