import { useEffect, useState } from 'react'
import './splash.css'

// The RMA icon: four pieces around one centre, on its own dark tile. Only the
// centre moves - it grows into place, then the splash leaves. Plays once per
// launch. The same geometry is in public/app-icon.svg.
export const PIECE = 'M100 94H174Q178 94 181 97L229 145Q232 148 232 152V188Q232 192 229 195L195 229Q192 232 188 232H152Q148 232 145 229L97 181Q94 178 94 174V100Q94 94 100 94Z'
const CENTRE = 'M250 188Q256 182 262 188L324 250Q330 256 324 262L262 324Q256 330 250 324L188 262Q182 256 188 250Z'

// The whole splash is 239ms: held fully opaque, then a quick fade. The
// centre pops in inside the hold so the mark reads before it leaves.
const TOTAL_MS = 239
const LEAVE_MS = 80
const HOLD_MS = TOTAL_MS - LEAVE_MS

// Without its tile the mark is cropped to its own edges, for a dark page header.
export function SplashMark({ className = 'splash-mark', animate = false, tile = true }) {
  return (
    <svg viewBox={tile ? '0 0 512 512' : '94 94 324 324'} className={className} aria-hidden="true">
      {tile && <rect width="512" height="512" rx="104" fill="#12121C" />}
      {[0, 90, 180, 270].map((turn) => (
        <path key={turn} d={PIECE} transform={`rotate(${turn} 256 256)`} fill="#FEFBF7" />
      ))}
      <path className={animate ? 'splash-centre' : undefined} d={CENTRE} fill="#4F3AFC" />
    </svg>
  )
}

// The mark in lines alone, one pixel wide at any size, in the colour of the text.
export function MarkOutline() {
  return (
    <svg viewBox="93 93 326 326" fill="none" stroke="currentColor" aria-hidden="true">
      {[0, 90, 180, 270].map((turn) => (
        <path key={turn} d={PIECE} transform={`rotate(${turn} 256 256)`} vectorEffect="non-scaling-stroke" />
      ))}
      <path d={CENTRE} vectorEffect="non-scaling-stroke" />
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
