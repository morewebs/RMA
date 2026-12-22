// Overlay windows (docs/shell-features.md) load the console's own page with
// `?window=<kind>` and show one feature component instead of the app.

const KIND = /^[a-z][a-z0-9]*(-[a-z0-9]+)*$/
// `chat` is the pop-out conversation window (chat-windows.js), not an overlay.
const NOT_OVERLAYS = new Set(['chat'])

export function overlayKind(search) {
  const kind = new URLSearchParams(search ?? '').get('window')
  return kind && kind.length <= 48 && KIND.test(kind) && !NOT_OVERLAYS.has(kind) ? kind : null
}

/** The loader for `src/features/<id>/overlays/<kind>.jsx`, or null. */
export function findOverlay(modules, kind) {
  if (!kind) return null
  const path = Object.keys(modules).find((each) => each.endsWith(`/overlays/${kind}.jsx`))
  return path ? modules[path] : null
}
