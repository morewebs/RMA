import { useEffect, useRef, useState } from 'react'
import { ArrowDown } from '@phosphor-icons/react'
import { isAway } from './latest.js'
import './reply-tools.css'

/// The way back to the end of a long chat. It floats over the messages, above
/// the message box, so nothing moves when it comes or goes.
export default function LatestButton({ scrollRef, threadRef, following, newest, onJump }) {
  const [away, setAway] = useState(false)
  const read = useRef(newest)
  useEffect(() => {
    const el = scrollRef.current
    const thread = threadRef.current
    if (!el || !thread) return
    const look = () => setAway(!following.current && isAway(el))
    look()
    el.addEventListener('scroll', look, { passive: true })
    const sizes = new ResizeObserver(look)
    sizes.observe(el)
    sizes.observe(thread)
    return () => {
      el.removeEventListener('scroll', look)
      sizes.disconnect()
    }
  }, [scrollRef, threadRef, following])
  useEffect(() => { if (!away) read.current = newest }, [away, newest])
  const fresh = away && newest !== read.current
  return (
    <button type="button" className="cv-latest" data-shown={away || undefined} data-new={fresh || undefined}
      inert={!away} aria-label={fresh ? 'Latest, new text' : 'Latest'} onClick={onJump}>
      <ArrowDown size={14} aria-hidden="true" />
      Latest
    </button>
  )
}
