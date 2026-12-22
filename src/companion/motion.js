// Both reduced-motion switches, live: the system's preference and the console's
// own data-reduce-motion attribute.

export function reducedMotion() {
  return document.documentElement.hasAttribute('data-reduce-motion')
    || Boolean(window.matchMedia?.('(prefers-reduced-motion: reduce)').matches)
}

export function watchReducedMotion(onChange) {
  const media = window.matchMedia?.('(prefers-reduced-motion: reduce)')
  const report = () => onChange(reducedMotion())
  const observer = new MutationObserver(report)
  observer.observe(document.documentElement, { attributes: true, attributeFilter: ['data-reduce-motion'] })
  media?.addEventListener('change', report)
  report()
  return () => {
    observer.disconnect()
    media?.removeEventListener('change', report)
  }
}
