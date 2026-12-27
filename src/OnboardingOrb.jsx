import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { harnessName } from './harness-names.js'
import { HarnessMark } from './brand-marks.jsx'
import { SplashMark } from './Splash.jsx'

// The Apps placed on the welcome sphere. The marks are the real ones each App
// ships, so the sphere names the product catalog without a word of list copy.
const ORB_APPS = ['kilo', 'codex', 'opencode', 'pi', 'grok', 'agy', 'claude', 'muse', 'freehand']

// Each tile's own light: the mark's brand color at very low strength, so the
// sphere reads as a room lit by its Apps rather than rainbow glass.
const HALOS = {
  claude: '217 119 87',
  codex: '122 152 255',
  grok: '196 206 226',
  pi: '240 144 130',
  opencode: '120 180 255',
  agy: '49 134 255',
  kilo: '240 196 102',
  muse: '72 142 255',
  freehand: '152 216 174',
}

const GOLDEN_ANGLE = Math.PI * (3 - Math.sqrt(5))
const SPEEDS = { welcome: 0.17, setup: 0.075, agents: 0.1, ready: 0.2 }

// Evenly spaced points on a unit sphere - the same layout at every size.
function spherePoints(count) {
  const points = []
  for (let i = 0; i < count; i += 1) {
    const y = 1 - ((i + 0.5) * 2) / count
    const ring = Math.sqrt(Math.max(0, 1 - y * y))
    const theta = GOLDEN_ANGLE * i
    points.push({ x: Math.cos(theta) * ring, y, z: Math.sin(theta) * ring })
  }
  return points
}

function seeded(index, salt) {
  const value = Math.sin(index * 127.1 + salt * 311.7) * 43758.5453123
  return value - Math.floor(value)
}

// A few dust motes around the sphere: depth and life without a texture image,
// kept sparse so the marks stay the only thing worth looking at.
function makeParticles(count) {
  return Array.from({ length: count }, (_, i) => {
    const angle = i * GOLDEN_ANGLE
    const radius = 0.2 + seeded(i, 1) * 0.27
    return {
      key: `p-${i}`,
      left: 50 + Math.cos(angle) * radius * 100,
      top: 50 + Math.sin(angle) * radius * 100,
      size: 1.2 + seeded(i, 2) * 1.4,
      opacity: 0.18 + seeded(i, 3) * 0.5,
    }
  })
}

// Both the OS preference and the app's own switch (html[data-reduce-motion]).
function useReducedMotion() {
  const read = () => (
    typeof window !== 'undefined'
    && (window.matchMedia('(prefers-reduced-motion: reduce)').matches
      || document.documentElement.hasAttribute('data-reduce-motion'))
  )
  const [reduced, setReduced] = useState(read)

  useEffect(() => {
    const media = window.matchMedia('(prefers-reduced-motion: reduce)')
    const sync = () => setReduced(read())
    media.addEventListener?.('change', sync)
    const observer = new MutationObserver(sync)
    observer.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ['data-reduce-motion'],
    })
    sync()
    return () => {
      media.removeEventListener?.('change', sync)
      observer.disconnect()
    }
  }, [])

  return reduced
}

// The first-run hero: a slowly turning sphere of the Apps RMA runs. It is one
// flat DOM layer per tile with a hand-projected sphere, so the marks stay crisp
// vector art and the bundle adds no 3D engine. Drag spins it with inertia;
// with reduced motion it settles into a fixed, readable constellation.
export default function OnboardingOrb({ step = 'welcome', installed = [], paused = false }) {
  const reduced = useReducedMotion()
  const rootRef = useRef(null)
  const tileRefs = useRef([])
  const view = useRef({
    yaw: 0.62,
    pitch: 0.14,
    velYaw: 0,
    velPitch: 0,
    parallaxX: 0,
    parallaxY: 0,
    targetX: 0,
    targetY: 0,
    width: 0,
    height: 0,
    dragging: false,
    pointerId: null,
    lastX: 0,
    lastY: 0,
  })
  const points = useMemo(() => spherePoints(ORB_APPS.length), [])
  const particles = useMemo(() => makeParticles(10), [])

  const paint = useCallback(() => {
    const root = rootRef.current
    if (!root) return
    const v = view.current
    const width = v.width || root.clientWidth || 560
    const height = v.height || root.clientHeight || 560
    const min = Math.min(width, height)
    const radius = min * 0.33
    const tile = Math.max(26, Math.min(76, min * 0.175))
    root.style.setProperty('--ob-tile-size', `${tile.toFixed(1)}px`)

    const yaw = v.yaw + v.parallaxX
    const pitch = Math.max(-1.1, Math.min(1.1, v.pitch + v.parallaxY))
    const cosYaw = Math.cos(yaw)
    const sinYaw = Math.sin(yaw)
    const cosPitch = Math.cos(pitch)
    const sinPitch = Math.sin(pitch)

    for (let i = 0; i < points.length; i += 1) {
      const p = points[i]
      const x1 = p.x * cosYaw + p.z * sinYaw
      const z1 = -p.x * sinYaw + p.z * cosYaw
      const y1 = p.y * cosPitch - z1 * sinPitch
      const z2 = p.y * sinPitch + z1 * cosPitch
      const depth = Math.max(0, Math.min(1, (z2 + 1) / 2))
      const element = tileRefs.current[i]
      if (!element) continue
      const scale = 0.5 + 0.6 * depth
      element.style.transform = `translate3d(${(x1 * radius).toFixed(2)}px, ${(y1 * radius).toFixed(2)}px, 0) scale(${scale.toFixed(3)})`
      element.style.opacity = (0.2 + 0.8 * depth ** 0.85).toFixed(3)
      element.style.filter = `brightness(${(0.62 + 0.5 * depth).toFixed(3)}) blur(${((1 - depth) * 1.1).toFixed(2)}px)`
      element.style.zIndex = String(10 + Math.round(depth * 990))
      element.style.setProperty('--depth', depth.toFixed(3))
    }
  }, [points])

  useLayoutEffect(() => {
    const root = rootRef.current
    if (!root) return undefined
    const measure = () => {
      const rect = root.getBoundingClientRect()
      view.current.width = rect.width
      view.current.height = rect.height
      paint()
    }
    measure()
    const observer = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(measure) : null
    observer?.observe(root)
    window.addEventListener('resize', measure)
    return () => {
      observer?.disconnect()
      window.removeEventListener('resize', measure)
    }
  }, [paint])

  useEffect(() => {
    const root = rootRef.current
    const v = view.current
    if (reduced) {
      v.dragging = false
      v.pointerId = null
      v.velYaw = 0
      v.velPitch = 0
      root?.removeAttribute('data-dragging')
    }
    paint()
    if (reduced || paused) return undefined

    let frame = 0
    let last = 0
    let running = false
    const speed = SPEEDS[step] ?? 0.16

    const tick = (now) => {
      if (!running) return
      if (!last) last = now
      const dt = Math.min(0.05, Math.max(0.001, (now - last) / 1000))
      last = now
      if (!v.dragging) {
        v.yaw += (speed + v.velYaw) * dt
        v.pitch += v.velPitch * dt
        const drag = Math.exp(-dt * 2.1)
        v.velYaw *= drag
        v.velPitch *= drag
        if (Math.abs(v.velYaw) < 0.001) v.velYaw = 0
        if (Math.abs(v.velPitch) < 0.001) v.velPitch = 0
        v.pitch = Math.max(-0.85, Math.min(0.85, v.pitch))
      }
      const ease = 1 - Math.exp(-dt * 5)
      v.parallaxX += (v.targetX - v.parallaxX) * ease
      v.parallaxY += (v.targetY - v.parallaxY) * ease
      paint()
      frame = requestAnimationFrame(tick)
    }

    const start = () => {
      if (running || document.hidden) return
      running = true
      last = 0
      frame = requestAnimationFrame(tick)
    }
    const stop = () => {
      running = false
      if (frame) cancelAnimationFrame(frame)
      frame = 0
    }
    const onVisibility = () => {
      if (document.hidden) stop()
      else start()
    }

    start()
    document.addEventListener('visibilitychange', onVisibility)
    return () => {
      stop()
      document.removeEventListener('visibilitychange', onVisibility)
    }
  }, [paint, paused, reduced, step])

  const onPointerDown = (event) => {
    if (reduced || paused) return
    if (event.pointerType === 'mouse' && event.button !== 0) return
    const root = rootRef.current
    if (!root) return
    const v = view.current
    v.dragging = true
    v.pointerId = event.pointerId
    v.lastX = event.clientX
    v.lastY = event.clientY
    v.velYaw = 0
    v.velPitch = 0
    root.dataset.dragging = 'true'
    try {
      root.setPointerCapture(event.pointerId)
    } catch {
      // Pointer capture is a nicety; the drag still works without it.
    }
  }

  const onPointerMove = (event) => {
    if (reduced || paused) return
    const root = rootRef.current
    if (!root) return
    const v = view.current
    const rect = root.getBoundingClientRect()
    if (rect.width > 0 && rect.height > 0) {
      const nx = (event.clientX - rect.left) / rect.width - 0.5
      const ny = (event.clientY - rect.top) / rect.height - 0.5
      v.targetX = Math.max(-0.5, Math.min(0.5, nx)) * 0.28
      v.targetY = Math.max(-0.5, Math.min(0.5, ny)) * 0.2
    }
    if (!v.dragging || event.pointerId !== v.pointerId) return
    const dx = event.clientX - v.lastX
    const dy = event.clientY - v.lastY
    v.lastX = event.clientX
    v.lastY = event.clientY
    const dYaw = dx * 0.0068
    const dPitch = dy * 0.0055
    v.yaw += dYaw
    v.pitch = Math.max(-0.85, Math.min(0.85, v.pitch + dPitch))
    v.velYaw = Math.max(-4, Math.min(4, dYaw * 60))
    v.velPitch = Math.max(-3, Math.min(3, dPitch * 60))
  }

  const endDrag = (event) => {
    const root = rootRef.current
    const v = view.current
    if (!root || !v.dragging) return
    if (event && v.pointerId != null && event.pointerId !== v.pointerId) return
    v.dragging = false
    v.pointerId = null
    root.removeAttribute('data-dragging')
    if (event && root.hasPointerCapture?.(event.pointerId)) {
      try {
        root.releasePointerCapture(event.pointerId)
      } catch {
        // Already released by the browser.
      }
    }
  }

  const onPointerLeave = () => {
    const v = view.current
    if (v.dragging) return
    v.targetX = 0
    v.targetY = 0
  }

  const label = `A sphere of the AI Apps RMA runs: ${ORB_APPS.map(harnessName).join(', ')}`

  return (
    <div
      ref={rootRef}
      className="ob-orb"
      data-step={step}
      data-reduced={reduced || undefined}
      role="img"
      aria-label={label}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={endDrag}
      onPointerCancel={endDrag}
      onLostPointerCapture={endDrag}
      onPointerLeave={onPointerLeave}
    >
      <div className="ob-orb-floor" aria-hidden="true" />
      <div className="ob-orb-aura" aria-hidden="true" />
      <div className="ob-orb-ring ob-orb-ring--c" aria-hidden="true" />
      <div className="ob-orb-ring ob-orb-ring--a" aria-hidden="true" />
      <div className="ob-orb-ring ob-orb-ring--b" aria-hidden="true" />
      <div className="ob-orb-field" aria-hidden="true">
        {particles.map((particle) => (
          <span
            key={particle.key}
            className="ob-orb-particle"
            style={{
              left: `${particle.left.toFixed(2)}%`,
              top: `${particle.top.toFixed(2)}%`,
              width: `${particle.size.toFixed(1)}px`,
              height: `${particle.size.toFixed(1)}px`,
              opacity: particle.opacity.toFixed(2),
            }}
          />
        ))}
      </div>
      <SplashMark className="ob-orb-core" />
      <div className="ob-orb-tiles" aria-hidden="true">
        {ORB_APPS.map((id, index) => (
          <div
            key={id}
            ref={(node) => {
              tileRefs.current[index] = node
            }}
            className="ob-orb-tile"
            data-app={id}
            data-ready={step === 'ready' && installed.includes(id) ? '' : undefined}
            style={{ '--depth': 0.5, '--halo': HALOS[id] ?? '150 170 220', opacity: 0 }}
          >
            <HarnessMark harness={id} size="49%" />
          </div>
        ))}
      </div>
    </div>
  )
}
