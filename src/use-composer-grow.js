import { useLayoutEffect, useRef, useState } from 'react'
import { growsTall } from './compact-composer.js'
import { animateMotion, motionAllowed } from './workspace-motion.js'

/**
 * Grows the message field with its text, and says when the text needs a row
 * of its own above the controls. That answer holds until the field is empty:
 * the wider row can fit on one line what the narrow one could not, and the
 * field must not jump between the two while somebody types. `folded` is whether
 * the controls are folded: that changes the field's height but not always its
 * width, so the field is fitted again.
 */
export function useComposerGrow(fieldRef, text, folded = false) {
  const [tall, setTall] = useState(false)
  const from = useRef(null)

  useLayoutEffect(() => {
    const field = fieldRef.current
    if (!field) return undefined
    const fit = () => {
      field.style.height = 'auto'
      const height = field.scrollHeight
      // A hidden pane measures nothing; it is fitted when it shows again.
      if (!height) return
      field.style.height = `${height}px`
      const style = getComputedStyle(field)
      const padding = parseFloat(style.paddingTop) + parseFloat(style.paddingBottom)
      const next = growsTall({ text, tall, height: height - padding, line: parseFloat(style.lineHeight) })
      if (next === tall) return
      from.current = field.getBoundingClientRect()
      setTall(next)
    }
    fit()
    if (typeof ResizeObserver === 'undefined') return undefined
    let width = field.clientWidth
    const watch = new ResizeObserver(() => {
      if (field.clientWidth === width) return
      width = field.clientWidth
      fit()
    })
    watch.observe(field)
    return () => watch.disconnect()
  }, [fieldRef, text, tall, folded])

  // The controls keep their places when the field changes rows, so only the
  // text travels: from where it was, to where it now sits.
  useLayoutEffect(() => {
    const field = fieldRef.current
    const start = from.current
    from.current = null
    if (!field || !start || !motionAllowed()) return
    const end = field.getBoundingClientRect()
    animateMotion(field, [
      { translate: `${start.left - end.left}px ${start.top - end.top}px` },
      { translate: '0 0' },
    ], { duration: 140, easing: 'cubic-bezier(.22, .72, .18, 1)' })
  }, [fieldRef, tall])

  return tall
}
