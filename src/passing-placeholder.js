import { useEffect, useState } from 'react'
import './passing-placeholder.css'

const PASSING_MS = 4000
/// As long as the fade out in passing-placeholder.css.
const FADE_MS = 160

/// A message box's placeholder that says something else for a moment. `note`
/// shows each time `when` becomes a new value, then the usual words return.
/// The words fade out, change while they are gone, and fade in.
export function usePassingPlaceholder(usual, note, when) {
  const [passing, setPassing] = useState(Boolean(when))
  useEffect(() => {
    setPassing(Boolean(when))
    if (!when) return
    const timer = setTimeout(() => setPassing(false), PASSING_MS)
    return () => clearTimeout(timer)
  }, [when])

  const wanted = passing ? note : usual
  const [shown, setShown] = useState(wanted)
  useEffect(() => {
    if (wanted === shown) return
    const timer = setTimeout(() => setShown(wanted), FADE_MS)
    return () => clearTimeout(timer)
  }, [wanted, shown])
  return { placeholder: shown, 'data-placeholder-fading': wanted !== shown || undefined }
}
