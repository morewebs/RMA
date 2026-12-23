import { useCallback, useLayoutEffect, useRef, useState } from 'react'

function Box({ shown, settled, onGone, children }) {
  const box = useRef(null)
  // What it last said stays readable while it closes.
  const last = useRef(null)
  if (shown) last.current = children
  const [fresh] = useState(() => settled.current)
  useLayoutEffect(() => {
    if (shown) return undefined
    let here = true
    // Empty when motion is reduced, and then it goes at once.
    const moving = box.current.getAnimations()
    if (!moving.length) { onGone(); return undefined }
    void Promise.allSettled(moving.map(({ finished }) => finished)).then(() => { if (here) onGone() })
    return () => { here = false }
  }, [shown, onGone])
  return (
    <div className="mm-gentle" ref={box} data-fresh={fresh || undefined} data-closing={!shown || undefined} inert={!shown}>
      <div className="mm-fold">{last.current}</div>
    </div>
  )
}

/** Something that comes and goes above the rest of the page. It opens and closes its space instead of making the page jump. */
export default function Fold({ shown, settled, children }) {
  const [mounted, setMounted] = useState(shown)
  if (shown && !mounted) setMounted(true)
  const gone = useCallback(() => setMounted(false), [])
  return shown || mounted ? <Box shown={shown} settled={settled} onGone={gone}>{children}</Box> : null
}
