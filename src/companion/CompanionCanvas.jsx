import { useEffect, useRef } from 'react'
import { t } from '../i18n/index.js'
import { drawCompanion } from './draw.js'
import { createFrameLoop } from './frame-loop.js'
import { watchReducedMotion } from './motion.js'
import { livePalette } from './palette.js'
import { STATES } from './states.js'

const MAX_DPR = 2

// One companion on one canvas. `size` is the canvas width (the body is 0.6 of
// it across), `overhang` the extra height above the body for particles.
export default function CompanionCanvas({
  engine, size, overhang = 0, pacing = 'raf', visible = true, state = 'idle', body = null, dancing = false,
  className = '',
}) {
  const ref = useRef(null)
  const loop = useRef(null)
  const live = useRef({})
  live.current = { pacing, visible, body }
  const height = size + overhang

  useEffect(() => {
    const canvas = ref.current
    const ctx = canvas?.getContext('2d')
    if (!ctx) return undefined
    const palette = livePalette()
    let onPage = true
    const draw = (dt) => {
      engine.update(dt)
      // Read every frame: the window may have moved to a screen of another scale.
      const dpr = Math.min(MAX_DPR, window.devicePixelRatio || 1)
      const w = Math.round(size * dpr)
      const h = Math.round(height * dpr)
      if (canvas.width !== w || canvas.height !== h) {
        canvas.width = w
        canvas.height = h
      }
      ctx.setTransform(1, 0, 0, 1, 0, 0)
      ctx.clearRect(0, 0, canvas.width, canvas.height)
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0)
      ctx.save()
      engine.applyDance(ctx, size, height, overhang)
      drawCompanion(ctx, engine, { width: size, height, overhang, palette, body: live.current.body })
      ctx.restore()
    }
    const made = createFrameLoop({
      draw,
      busy: () => engine.busy,
      visible: () => live.current.visible && onPage && document.visibilityState !== 'hidden',
      interval: () => {
        const rate = live.current.pacing
        if (rate === 'raf') return 0
        return 1000 / (engine.state === 'asleep' ? rate.asleepFps : rate.fps)
      },
      nextEventIn: () => engine.nextEventIn(),
    })
    loop.current = made
    engine.onWake = made.wake
    const stopMotion = watchReducedMotion((reduced) => {
      engine.setReduced(reduced)
      made.wake()
    })
    const shown = () => made.wake()
    document.addEventListener('visibilitychange', shown)
    const seen = typeof IntersectionObserver === 'function'
      ? new IntersectionObserver(([entry]) => {
        onPage = entry.isIntersecting
        if (onPage) made.wake()
      })
      : null
    seen?.observe(canvas)
    made.wake()
    return () => {
      made.stop()
      stopMotion()
      seen?.disconnect()
      document.removeEventListener('visibilitychange', shown)
      if (engine.onWake === made.wake) engine.onWake = null
    }
  }, [engine, size, height, overhang])

  useEffect(() => {
    engine.setState(state)
    loop.current?.wake()
  }, [engine, state])

  useEffect(() => {
    engine.setDancing(dancing)
    loop.current?.wake()
  }, [engine, dancing])

  useEffect(() => { loop.current?.wake() }, [visible, body])

  return (
    <canvas
      ref={ref}
      className={className}
      style={{ width: size, height }}
      role="img"
      aria-label={t('Companion: {state}', { state: t((STATES[state] ?? STATES.idle).spoken) })}
    />
  )
}
