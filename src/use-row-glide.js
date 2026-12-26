import { useLayoutEffect, useRef } from 'react'
import { animateMotion, motionAllowed } from './workspace-motion.js'

const ID = 'row-glide'

/**
 * Slides what stands in a row to its new place when `words`, the text that
 * decides the widths in it, change. In a row that wraps, that can be another line. A child takes part by its `data-picker`
 * or `data-glide` name.
 */
export function useRowGlide(rowRef, words) {
  const places = useRef(new Map())
  const width = useRef(0)
  useLayoutEffect(() => {
    const row = rowRef.current
    if (!row) return
    const before = places.current
    places.current = new Map()
    // A row that was resized meanwhile has no old places to come from.
    const resized = width.current !== row.clientWidth
    width.current = row.clientWidth
    for (const child of row.children) {
      const name = child.dataset.picker ?? child.dataset.glide
      if (!name) continue
      // The place in the layout, whatever is still moving.
      const place = { left: child.offsetLeft, top: child.offsetTop }
      places.current.set(name, place)
      const from = before.get(name) ?? place
      // Where it is now, if it was still on its way.
      const [atX = 0, atY = 0] = getComputedStyle(child).translate.split(' ').map((part) => parseFloat(part) || 0)
      const x = from.left - place.left + atX
      const y = from.top - place.top + atY
      if (resized || Math.max(Math.abs(x), Math.abs(y)) < 1 || !motionAllowed()) continue
      for (const animation of child.getAnimations()) if (animation.id === ID) animation.cancel()
      animateMotion(child, [{ translate: `${x}px ${y}px` }, { translate: '0 0' }],
        { id: ID, duration: 180, easing: 'cubic-bezier(.22, .72, .18, 1)' })
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [rowRef, words])
}
