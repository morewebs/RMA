// What may be dragged onto the island. Files are taken; anything else is
// refused, because the webview's own answer to a dropped link is to open it.

const EVENTS = ['dragenter', 'dragover', 'dragleave', 'drop']
const carriesFiles = (event) => [...(event.dataTransfer?.types ?? [])].includes('Files')

function listen(target, handler) {
  for (const type of EVENTS) target.addEventListener(type, handler, { capture: true })
  return () => {
    for (const type of EVENTS) target.removeEventListener(type, handler, { capture: true })
  }
}

function refuse(event) {
  if (event.type === 'dragleave') return
  event.preventDefault()
  if (event.dataTransfer) event.dataTransfer.dropEffect = 'none'
}

/** Refuses every drop on `target`; returns the undo. */
export const refuseDrops = (target) => listen(target, refuse)

/**
 * Takes dragged files. A drag crosses many elements, so only the first enter
 * and the last leave are told. `over` hears every movement, `drop` the files.
 */
export function acceptDrops(target, { enter, over, leave, drop }) {
  // The elements the drag is inside. A count would never come back to zero: a
  // node taken out of the page while the drag is on it sends no leave.
  let inside = []
  return listen(target, (event) => {
    if (!carriesFiles(event)) return refuse(event)
    if (event.type === 'dragenter') {
      event.preventDefault()
      inside.push(event.target)
      if (inside.length === 1) enter?.(event)
    } else if (event.type === 'dragover') {
      event.preventDefault()
      event.dataTransfer.dropEffect = 'copy'
      over?.(event)
    } else if (event.type === 'dragleave') {
      if (!inside.length) return
      inside.splice(inside.lastIndexOf(event.target), 1)
      inside = inside.filter((node) => node?.isConnected !== false)
      if (!inside.length) leave?.(event)
    } else {
      event.preventDefault()
      inside = []
      drop?.(event)
    }
  })
}
