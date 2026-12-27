import { createContext, useContext, useLayoutEffect, useState, useSyncExternalStore } from 'react'
import { composerIsCompact } from './compact-composer.js'
import { isMobile } from './platform.js'

// Layout is independent of the platform. A narrow browser shares the
// native phone controls without gaining access to Android or Tauri APIs.
export const PhoneLayoutContext = createContext(false)
export const PHONE_WEB_QUERY = '(max-width: 639px), (pointer: coarse) and (max-height: 500px) and (max-width: 960px)'

export function usePhoneLayout() {
  const narrowWeb = useContext(PhoneLayoutContext)
  return isMobile || narrowWeb
}

function watchWidth(onChange) {
  const media = window.matchMedia(PHONE_WEB_QUERY)
  media.addEventListener('change', onChange)
  return () => media.removeEventListener('change', onChange)
}

export function useNarrowWeb() {
  return useSyncExternalStore(watchWidth, () => window.matchMedia(PHONE_WEB_QUERY).matches, () => false)
}

const COMPACT_COMPOSER_QUERY = '(max-width: 480px)'
function watchComposerWidth(onChange) {
  const media = window.matchMedia(COMPACT_COMPOSER_QUERY)
  media.addEventListener('change', onChange)
  return () => media.removeEventListener('change', onChange)
}
/**
 * Whether the composer folds its pickers: in a narrow window, or when the
 * view holding it (`viewRef`) is narrower than the full row of pickers. With
 * `foldInSplit`, also whenever that view shares the window with another: going
 * into or out of a split resizes it, so the same observer notices.
 */
export function useCompactComposer(viewRef, limit, foldInSplit = false) {
  const narrowWindow = useSyncExternalStore(watchComposerWidth, () => window.matchMedia(COMPACT_COMPOSER_QUERY).matches, () => false)
  // A boolean, so only crossing the line re-renders: the width itself
  // changes on every frame of a pane resize.
  const [narrowView, setNarrowView] = useState(false)
  useLayoutEffect(() => {
    const view = viewRef?.current
    if (!view || typeof ResizeObserver === 'undefined') return undefined
    const measure = () => setNarrowView(composerIsCompact(view.getBoundingClientRect().width, foldInSplit && Boolean(view.closest('.split-area.is-split')), limit))
    measure()
    const watch = new ResizeObserver(measure)
    watch.observe(view)
    return () => watch.disconnect()
  }, [viewRef, limit, foldInSplit])
  return narrowWindow || narrowView
}

// Lower than this a New chat page has no room over its message box for the
// headline, so the project moves to the line on top of the box.
const SHORT_VIEW_HEIGHT = 290

/** Whether the view (`viewRef`) is that low. */
export function useShortView(viewRef) {
  const [short, setShort] = useState(false)
  useLayoutEffect(() => {
    const view = viewRef.current
    if (!view || typeof ResizeObserver === 'undefined') return undefined
    // A phone keeps the keyboard's room as padding.
    const measure = () => {
      const height = view.clientHeight - (parseFloat(getComputedStyle(view).paddingBottom) || 0)
      setShort(view.clientHeight > 0 && height < SHORT_VIEW_HEIGHT)
    }
    measure()
    const watch = new ResizeObserver(measure)
    watch.observe(view)
    return () => watch.disconnect()
  }, [viewRef])
  return short
}
