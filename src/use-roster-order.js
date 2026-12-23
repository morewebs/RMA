import { useLayoutEffect, useRef, useState } from 'react'
import { rosterOrder } from './team.js'

const still = () => document.documentElement.hasAttribute('data-reduce-motion')
  || window.matchMedia('(prefers-reduced-motion: reduce)').matches

/// The workers in the order the card shows them. Whoever waits for the user
/// rises to the top, and the rows glide to their new places. While the pointer
/// or the focus is in the list the order holds, so a row never leaves from
/// under a click; it settles on `release`.
export function useRosterOrder(listRef, members) {
  const held = useRef([])
  const tops = useRef(null)
  const [, setReleased] = useState(0)
  const busy = Boolean(listRef.current?.matches(':hover, :focus-within'))
  const ordered = rosterOrder(members, busy ? held.current : null)
  const key = ordered.map(({ session }) => session.id).join(' ')

  // Where the rows stand just before they move. Read now: a question may have
  // folded shut since the last move, and an old position would start the glide
  // somewhere the row no longer is.
  if (listRef.current && key !== held.current.join(' ')) {
    tops.current = new Map([...listRef.current.children].map((row) => [row.dataset.worker, row.offsetTop]))
  }

  useLayoutEffect(() => {
    held.current = key ? key.split(' ') : []
    const before = tops.current
    tops.current = null
    if (!before?.size || still()) return
    for (const row of listRef.current?.children ?? []) {
      const from = before.get(row.dataset.worker)
      if (!row.animate) continue
      if (from === undefined) {
        row.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 180, easing: 'ease-out' })
      } else if (from !== row.offsetTop) {
        row.animate([{ transform: `translateY(${from - row.offsetTop}px)` }, { transform: 'none' }],
          { duration: 260, easing: 'cubic-bezier(.22, .72, .18, 1)' })
      }
    }
  }, [key, listRef])

  return { ordered, release: () => setReleased((n) => n + 1) }
}
