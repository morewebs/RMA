import { useEffect, useLayoutEffect, useRef } from 'react'
import { beginSwitch, hostCursor, isAdrift, pressedIn, takeCursor } from './composer-cursor.js'

// A palette or a menu that opened the chat is still closing as the chat mounts.
const LAYER_MS = 400

/**
 * The cursor of one message box (composer-cursor.js holds the rule). `held`
 * leaves it to something else, as a message Search is about to show. A phone's
 * keyboard never opens by itself.
 */
export function useComposerCursor(inputRef, viewRef, { id, focused = true, phone = false, held = false }) {
  const off = !focused || phone || held
  const offNow = useRef(off)
  offNow.current = off

  // Before the browser takes the next key, so none is lost in between.
  useLayoutEffect(() => {
    if (offNow.current || pressedIn(viewRef.current)) return undefined
    const until = performance.now() + LAYER_MS
    let frame = 0
    const take = () => {
      if (offNow.current) return
      if (takeCursor(inputRef.current, viewRef.current) === 'layer' && performance.now() < until) frame = requestAnimationFrame(take)
    }
    take()
    return () => {
      cancelAnimationFrame(frame)
      if (!offNow.current) beginSwitch()
    }
  }, [id, focused, inputRef, viewRef])

  useEffect(() => hostCursor(id, () => {
    if (!offNow.current) takeCursor(inputRef.current, viewRef.current)
  }), [id, inputRef, viewRef])

  // Answering a question or pressing Try again takes that button away.
  const lastHere = useRef(null)
  useEffect(() => {
    const view = viewRef.current
    if (!view) return undefined
    const note = ({ target }) => { lastHere.current = target }
    view.addEventListener('focusin', note)
    return () => view.removeEventListener('focusin', note)
  }, [viewRef])
  useEffect(() => {
    const was = lastHere.current
    if (!was || !isAdrift(was, document.body)) return
    lastHere.current = null
    if (!offNow.current && isAdrift(document.activeElement, document.body)) takeCursor(inputRef.current, viewRef.current)
  })
}
