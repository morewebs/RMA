import { useLayoutEffect, useMemo, useRef } from 'react'
import { haptic } from '../haptics.js'
import { backPreview } from './back-preview.js'
import { createDrag } from './drag.js'
import { createMover } from './mover.js'
import { takePassedDrags } from './passed-drag.js'
import { SPRINGS, resist, restFor } from './spring.js'

const DIM = 0.4
const PARALLAX = 48
// How far a back gesture pulls the page over the drawer before it is let go.
const LEAN = 0.2

/**
 * The phone's drawer: the page slides right over a sidebar that stays put.
 * It follows the finger, keeps a flick's speed and can be caught on its way.
 *
 * `frameRef` holds the sidebar and the sheet. The frame says where the drawer
 * is in `data-drawer`: `open` at rest, `moving` in between, absent when shut.
 */
export function usePhoneDrawer(frameRef, { enabled, swipe = true, open, setOpen }) {
  const latest = useRef(null)
  latest.current = { swipe, open, setOpen }

  const drawer = useMemo(() => {
    if (!enabled) return null
    let sheet, sidebar, dim, width = 0
    let from = 0
    let side = 0
    const measure = () => {
      const frame = frameRef.current
      sheet = frame?.querySelector(':scope > .app-sheet')
      sidebar = frame?.querySelector(':scope > .sidebar')
      dim = sheet?.querySelector(':scope > .sb-backdrop')
      width = sidebar?.offsetWidth ?? 0
      return Boolean(sheet && width)
    }
    const state = (value) => {
      const frame = frameRef.current
      if (!frame) return
      if (value) frame.dataset.drawer = value
      else delete frame.dataset.drawer
    }
    const mover = createMover({
      physics: SPRINGS.drawer,
      paint: (value) => [
        [sheet, { transform: `translate3d(${value * width}px, 0, 0)` }],
        [sidebar, { transform: `translate3d(${(Math.min(1, value) - 1) * PARALLAX}px, 0, 0)` }],
        [dim, { opacity: String(Math.max(0, Math.min(1, value)) * DIM) }],
      ],
      onRest(value) {
        state(value ? 'open' : null)
        // At rest nothing needs a layer of its own, and a transform would
        // hold everything fixed inside the sheet.
        if (!value && sheet) sheet.style.transform = ''
        if (value && sidebar) sidebar.style.transform = ''
      },
    })
    const go = (next, velocity) => {
      if (!measure()) return
      if (mover.target === next && (mover.moving || mover.value === next) && velocity == null) return
      state('moving')
      mover.to(next, velocity)
    }
    const drag = createDrag({
      // A page or a sheet over the app has its own drag.
      may: (event) => latest.current.swipe && !event.target.closest('[data-phone-page], [data-phone-sheet]') && measure(),
      start(delta) {
        const at = mover.value
        if (delta < 0 ? at <= 0 : at >= 1) return false
        from = mover.grab()
        side = from >= 0.5 ? 1 : 0
        state('moving')
        return true
      },
      move(distance) {
        const at = resist(from + distance / width, 0, 1, 0)
        const now = at >= 0.5 ? 1 : 0
        if (now !== side) haptic('tick')
        side = now
        mover.set(at)
      },
      end({ velocity, cancelled }) {
        const next = cancelled ? Number(latest.current.open) : restFor([0, 1], mover.value, velocity / width, width)
        // The page leaves with the finger; React hears about it after.
        mover.to(next, velocity / width)
        if (Boolean(next) !== latest.current.open) latest.current.setOpen(Boolean(next))
      },
    })
    return { mover, go, drag, state, measure }
  }, [enabled, frameRef])

  useLayoutEffect(() => {
    if (!drawer) return undefined
    return () => {
      drawer.mover.clear()
      drawer.state(null)
    }
  }, [drawer])

  useLayoutEffect(() => (drawer ? takePassedDrags(frameRef, drawer.drag) : undefined), [drawer, frameRef])

  // The page and the drawer change in one commit, so they start in one frame.
  useLayoutEffect(() => {
    if (drawer && !drawer.drag.active) drawer.go(open ? 1 : 0)
  }, [drawer, open])

  useLayoutEffect(() => {
    if (!drawer || !open) return undefined
    return backPreview.add({
      lean(amount) {
        if (drawer.drag.active || !drawer.measure()) return
        drawer.state('moving')
        drawer.mover.set(1 - amount * LEAN)
      },
      rest: () => drawer.mover.to(1),
    })
  }, [drawer, open])

  // Turning the phone changes how far the page has to go.
  useLayoutEffect(() => {
    if (!drawer || typeof ResizeObserver === 'undefined' || !frameRef.current) return undefined
    const sizes = new ResizeObserver(() => {
      if (!drawer.mover.moving && !drawer.drag.active && drawer.mover.value === 1 && drawer.measure()) drawer.mover.set(1)
    })
    sizes.observe(frameRef.current)
    return () => sizes.disconnect()
  }, [drawer, frameRef])

  if (!drawer) return undefined
  const { active: _, ...handlers } = drawer.drag
  return handlers
}
