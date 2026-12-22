import { useEffect, useRef } from 'react'
import { MARK_COLORS } from '../brand-mark.js'
import { isMobile } from '../platform.js'
import { ambientLoop } from './ambient-loop.js'
import {
  BANDS, createVoice, createWalker, glowBreath, placeWalker, POKE_HOP, pokeHit, seedParticles, stepParticle, stepWalker,
} from './band.js'
import { drawCompanion } from './draw.js'
import { CompanionEngine } from './engine.js'
import { companionCue } from './live.js'
import { reducedMotion, watchReducedMotion } from './motion.js'
import { livePalette, parseColor, rgba } from './palette.js'
import { useCompanionPrefs } from './use-prefs.js'
import './band.css'

const CAST_WIDTH = 340
const EDGE = 18
const FLOOR_GAP = 8
const ENGINE_STEP = 1 / 30

const voice = createVoice()
/** While someone dictates, the bands' light and particles follow the voice (0 to 1). */
export const setBandVoice = (level) => voice.set(level)

// Only a poke makes a sound: a wave every few seconds would not be quiet.
const pokeCue = (id) => { if (id === 'companion-poke') companionCue(id) }

function Band({ id }) {
  const canvas = useRef(null)
  const api = useRef(null)

  useEffect(() => {
    const node = canvas.current
    const ctx = node?.getContext('2d')
    const theme = BANDS[id]
    if (!ctx || !theme) return undefined
    const palette = livePalette()
    const tint = parseColor(MARK_COLORS[theme.color])
    const walkers = theme.cast.map((spec) => {
      const engine = new CompanionEngine({ cue: pokeCue })
      engine.setState(spec.state ?? 'idle', true)
      return { ...createWalker(spec), engine }
    })
    let particles = null
    let pointer = null
    let strength = 0
    let time = 0
    let placed = false
    let reduced = reducedMotion()

    const draw = (step) => {
      const dt = reduced ? 0 : step
      time += dt
      const w = node.clientWidth
      const h = node.clientHeight
      if (!w || !h) return
      const dpr = Math.min(2, window.devicePixelRatio || 1)
      if (node.width !== Math.round(w * dpr) || node.height !== Math.round(h * dpr)) {
        node.width = Math.round(w * dpr)
        node.height = Math.round(h * dpr)
      }
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0)
      ctx.clearRect(0, 0, w, h)

      const level = reduced ? 0 : voice.step(dt)
      const breath = glowBreath(time, level)
      const glow = ctx.createRadialGradient(w * 0.92, -h * 0.15, 0, w * 0.92, -h * 0.15, Math.max(w, h) * 0.55 * breath)
      glow.addColorStop(0, rgba(tint, 0.22 * breath))
      glow.addColorStop(0.5, rgba(tint, 0.06))
      glow.addColorStop(1, rgba(tint, 0))
      ctx.fillStyle = glow
      ctx.fillRect(0, 0, w, h)

      particles ??= seedParticles(w, h)
      strength += ((pointer && !reduced ? 1 : 0) - strength) * Math.min(1, dt * 4)
      for (const p of particles) {
        const { alpha, r } = stepParticle(p, dt, { w, h, t: time, pointer, strength, voice: level })
        ctx.fillStyle = rgba(p.white ? [255, 255, 255] : tint, alpha)
        ctx.beginPath()
        ctx.arc(p.x, p.y, r, 0, Math.PI * 2)
        ctx.fill()
      }

      const left = Math.max(0, w - CAST_WIDTH - EDGE)
      const right = w - EDGE
      if (!placed) {
        placed = true
        for (const walker of walkers) placeWalker(walker, left, right)
      }
      for (const walker of walkers) {
        const { size } = walker.spec
        const { engine } = walker
        if (!reduced) {
          const did = stepWalker(walker, dt, left, right)
          if (did.emote) engine.triggerEmote(did.emote)
          if (did.wave) engine.greet()
          if (did.landed) engine.squash()
        }
        // Eyes on the pointer while it is over the band, else where it walks.
        if (pointer) {
          engine.lookAt(
            Math.max(-1, Math.min(1, (pointer.x - walker.x) / 160)),
            Math.max(-1, Math.min(1, (pointer.y - (h - size * 0.6)) / 120)),
          )
        } else {
          engine.lookAt(walker.dir * 0.5, 0.1)
        }
        for (let rest = dt; rest > 0; rest -= ENGINE_STEP) engine.update(Math.min(rest, ENGINE_STEP))
        const top = h - FLOOR_GAP - size * 0.78
        ctx.save()
        ctx.translate(walker.x - size / 2, top - walker.hop)
        drawCompanion(ctx, engine, { width: size, height: size, palette, body: MARK_COLORS[walker.spec.color] })
        ctx.restore()
      }
    }

    const handle = ambientLoop().add({ element: node, draw, still: () => reduced })
    const stop = watchReducedMotion((value) => {
      reduced = value
      for (const { engine } of walkers) engine.setReduced(value)
      handle.wake()
    })
    const resized = typeof ResizeObserver === 'function' ? new ResizeObserver(() => handle.wake()) : null
    resized?.observe(node)
    const at = (event) => {
      const box = node.getBoundingClientRect()
      return { x: event.clientX - box.left, y: event.clientY - box.top }
    }
    api.current = {
      move(event) { pointer = at(event) },
      leave() { pointer = null },
      poke(event) {
        if (reduced) return
        const { x } = at(event)
        for (const walker of walkers) {
          if (!pokeHit(walker, x)) continue
          walker.engine.poke()
          walker.hopV = POKE_HOP
        }
      },
    }
    return () => {
      api.current = null
      resized?.disconnect()
      stop()
      handle.remove()
    }
  }, [id])

  return (
    <div
      className="pb-band"
      aria-hidden="true"
      onPointerMove={(event) => api.current?.move(event)}
      onPointerLeave={() => api.current?.leave()}
      onClick={(event) => api.current?.poke(event)}
    >
      <canvas ref={canvas} className="pb-canvas" />
    </div>
  )
}

/** A tool page's living header. Its height is held from the first paint. */
export default function PageBand({ id }) {
  const { headers } = useCompanionPrefs()
  // A phone has no switch for them, so it has none.
  return headers && !isMobile ? <Band id={id} /> : null
}
