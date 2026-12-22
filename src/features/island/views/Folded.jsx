import { useEffect, useState } from 'react'
import { MusicNote } from '@phosphor-icons/react'
import { motionAllowed } from '../../../workspace-motion.js'
import Face from './Face.jsx'

// The resting face blinks or glances every 2.5 to 6 s. No timer with motion
// reduced.
function useLife(alive) {
  const [life, setLife] = useState('')
  useEffect(() => {
    if (!alive || !motionAllowed()) return undefined
    let timer
    const rest = () => {
      timer = setTimeout(() => {
        // Motion can be switched off while the island rests.
        if (motionAllowed()) setLife(Math.random() < 0.55 ? 'is-blink' : 'is-glance')
        timer = setTimeout(() => { setLife(''); rest() }, 700)
      }, 2500 + Math.random() * 3500)
    }
    rest()
    return () => {
      clearTimeout(timer)
      setLife('')
    }
  }, [alive])
  return life
}

/** `content` is the folded line, or null for the face; `empty` draws the bare shape. */
export default function Folded({ content, empty, slot, prefs, bots }) {
  const life = useLife(!content && !empty)
  if (empty) return null
  return (
    <div className="isl-folded">
      {content ? (
        <>
          {content.dot && <span className={`isl-usage-dot is-${content.dot}`} aria-hidden="true" />}
          {content.note && <MusicNote aria-hidden="true" />}
          <span className="isl-folded-text">{content.text}</span>
        </>
      ) : slot && <Face slot={{ ...slot, state: 'idle' }} prefs={prefs} bots={bots} size={18} life={life} />}
    </div>
  )
}
