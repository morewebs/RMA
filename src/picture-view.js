// Zoom is measured against the original picture. Offsets are screen pixels
// from the centre of the stage, even when the picture is turned sideways.
const centre = { x: 0, y: 0 }
export const MAX_ZOOM = 8

export function fitPicture(naturalWidth, naturalHeight, stageWidth, stageHeight, turns = 0) {
  const [width, height] = turns % 2 ? [naturalHeight, naturalWidth] : [naturalWidth, naturalHeight]
  if (!width || !height || !stageWidth || !stageHeight) return null
  const fit = Math.min(1, stageWidth / width, stageHeight / height)
  return { width, height, turns, fit, zoom: fit, ...centre }
}

export function movePicture(view, zoom, from = centre, to = from) {
  const next = Math.max(view.fit, Math.min(MAX_ZOOM, zoom))
  if (next === view.fit) return { ...view, zoom: next, ...centre }
  // Keep the point under the cursor (or between the fingers) in place.
  // Never move an edge past where it was in the fitted view.
  function offset(axis, size) {
    const room = size * (next - view.fit) / 2
    const pos = to[axis] - (from[axis] - view[axis]) * next / view.zoom
    return Math.max(-room, Math.min(room, pos))
  }
  return { ...view, zoom: next, x: offset('x', view.width), y: offset('y', view.height) }
}

export function pinchPicture(view, fixed, from, to) {
  const distance = (p) => Math.max(1, Math.hypot(p.x - fixed.x, p.y - fixed.y))
  const middle = (p) => ({ x: (p.x + fixed.x) / 2, y: (p.y + fixed.y) / 2 })
  return movePicture(view, view.zoom * distance(to) / distance(from), middle(from), middle(to))
}

// A suggested name can come from a remote chat. Only offer downloads of
// raster images, and take the extension from the image, not the suggestion.
export function pictureName(name, type) {
  const format = /^image\/(png|jpeg|webp|gif|avif|bmp)(?:;|$)/i.exec(type)?.[1].toLowerCase()
  if (!format) return null
  const stem = String(name ?? '').split(/[\\/]/).pop().replace(/\.[^.]*$/, '')
    .replace(/[<>:"|?*\u202a-\u202e\u2066-\u2069]/g, '').trim().slice(0, 120)
  return (stem || 'Picture') + '.' + (format === 'jpeg' ? 'jpg' : format)
}
