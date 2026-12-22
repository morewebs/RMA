import { useEffect, useState } from 'react'
import { ARCS, DOTS } from './brand-mark.js'
import './splash.css'

// The locked mark (brand-mark.js): the dots are the only thing that moves -
// they grow into place, clockwise, then the splash leaves. Plays once per
// launch.

// The whole splash is 239ms: held fully opaque, then a quick fade. The
// dots pop in inside the hold so the mark reads before it leaves.
const TOTAL_MS = 239
const LEAVE_MS = 80
const HOLD_MS = TOTAL_MS - LEAVE_MS

export function SplashMark({ className = 'splash-mark', animate = false }) {
  return (
    <svg viewBox="0 0 200 200" className={className} aria-hidden="true">
      {ARCS.map(([color, d]) => (
        <path key={color} d={d} stroke={color} strokeWidth="24" strokeLinecap="round" fill="none" />
      ))}
      {DOTS.map(([fill, cx, cy], i) => (
        <circle
          key={fill}
          className={animate ? 'splash-dot' : undefined}
          style={animate ? { animationDelay: `${20 + i * 30}ms` } : undefined}
          cx={cx}
          cy={cy}
          r="12"
          fill={fill}
        />
      ))}
    </svg>
  )
}

export default function Splash() {
  const [leaving, setLeaving] = useState(false)
  const [gone, setGone] = useState(false)

  useEffect(() => {
    const start = setTimeout(() => setLeaving(true), HOLD_MS)
    const end = setTimeout(() => setGone(true), TOTAL_MS)
    return () => {
      clearTimeout(start)
      clearTimeout(end)
    }
  }, [])

  if (gone) return null

  return (
    <div className={`splash${leaving ? ' splash-leaving' : ''}`} aria-hidden="true">
      <SplashMark animate />
    </div>
  )
}
