import { useLayoutEffect } from 'react'
import { KEYBOARD_EVENT } from './native.js'

/**
 * On a phone the message box floats over the messages. This keeps its height
 * in `--composer-height` on the view, so the last message can end above it.
 */
export function useComposerRoom(viewRef, enabled) {
  useLayoutEffect(() => {
    const view = viewRef.current
    const composer = enabled && view?.querySelector('.cv-composer')
    if (!composer || typeof ResizeObserver === 'undefined') return undefined
    const measure = () => view.style.setProperty('--composer-height', `${composer.offsetHeight}px`)
    measure()
    const sizes = new ResizeObserver(measure)
    sizes.observe(composer, { box: 'border-box' })
    // Captured, so the room is there before the thread scrolls to its end.
    window.addEventListener(KEYBOARD_EVENT, measure, true)
    return () => {
      sizes.disconnect()
      window.removeEventListener(KEYBOARD_EVENT, measure, true)
      view.style.removeProperty('--composer-height')
    }
  }, [viewRef, enabled])
}
