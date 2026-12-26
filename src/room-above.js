// How tall something that opens upward from the message box may be: up to
// the top of the pane it is in, so a short split pane never cuts it off.

const GAP = 8
const LEAST = 120

export function roomFor({ bottom, paneTop }) {
  return Math.max(LEAST, Math.floor(bottom - Math.max(0, paneTop) - GAP))
}

// Keeps `--room-above` on the element while it is open; returns the end of it.
export function roomAbove(el) {
  if (!el) return undefined
  const pane = el.closest('.cv-main, .newchat')
  const place = () => {
    const paneTop = Math.max(pane?.getBoundingClientRect().top ?? 0, window.visualViewport?.offsetTop ?? 0)
    el.style.setProperty('--room-above', `${roomFor({ bottom: el.getBoundingClientRect().bottom, paneTop })}px`)
  }
  place()
  const watch = new ResizeObserver(place)
  if (pane) watch.observe(pane)
  if (el.parentElement) watch.observe(el.parentElement)
  window.visualViewport?.addEventListener('resize', place)
  return () => {
    watch.disconnect()
    window.visualViewport?.removeEventListener('resize', place)
  }
}
