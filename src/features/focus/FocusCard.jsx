import { useEffect, useRef, useState } from 'react'
import { clock, noticeLabel, phaseName, remainingSeconds } from './focus.js'
import './focus.css'

function useVisibleClock(ref, ticking) {
  const [, redraw] = useState(0)
  useEffect(() => {
    const node = ref.current
    if (!node || !ticking) return
    let interval
    let inView = typeof IntersectionObserver === 'undefined'
    const refresh = () => redraw((count) => count + 1)
    const sync = () => {
      if (inView && !document.hidden) {
        if (interval == null) {
          refresh()
          interval = setInterval(refresh, 500)
        }
      } else {
        clearInterval(interval)
        interval = undefined
      }
    }
    const observer = inView ? null : new IntersectionObserver(([entry]) => {
      inView = entry.isIntersecting
      sync()
    })
    observer?.observe(node)
    document.addEventListener('visibilitychange', sync)
    sync()
    return () => {
      observer?.disconnect()
      clearInterval(interval)
      document.removeEventListener('visibilitychange', sync)
    }
  }, [ref, ticking])
  return Date.now()
}

// Presentation and controls only. The host supplies the native snapshot and
// command dispatcher; it can also render this card without a live subscription.
export default function FocusCard({ state, onAction, pending = false, unavailable = false }) {
  const ref = useRef(null)
  const ticking = state?.deadline != null || state?.noticeUntil > Date.now()
  const now = useVisibleClock(ref, ticking)
  const active = Boolean(state?.phase)
  const working = active && !state.paused
  const subtitle = !state ? (unavailable ? 'Unavailable' : 'Loading')
    : !state.enabled ? 'Off' : !active ? 'Ready' : state.paused ? 'Paused' : phaseName(state.phase)
  const action = !active ? 'Start' : working ? 'Pause' : 'Resume'
  const seconds = active ? remainingSeconds(state, now) : (state?.workMinutes ?? 25) * 60
  const notice = noticeLabel(state, now)
  return (
    <div ref={ref} className="pn-row focus-card" role="group" aria-label="Focus timer controls">
      <div className="focus-card-reading">
        <div className="focus-clock" role="timer" aria-label="Time remaining">{clock(seconds)}</div>
        <div className="pn-detail">{subtitle}</div>
      </div>
      <div className="pn-actions focus-card-actions">
        <button
          className="pn-btn focus-stop"
          type="button"
          data-active={active}
          disabled={!active}
          aria-disabled={pending || undefined}
          onClick={() => { if (!pending) onAction('stop') }}
        >Stop</button>
        <button
          className="pn-btn focus-primary"
          type="button"
          disabled={!state?.enabled}
          aria-disabled={pending || undefined}
          onClick={() => { if (!pending) onAction(action.toLowerCase()) }}
        >{action}</button>
      </div>
      <div className="focus-notice" role="status">
        {notice && <span key={state.noticeId}>{notice}</span>}
      </div>
    </div>
  )
}
