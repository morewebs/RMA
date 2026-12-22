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
  let depth = 0
  return listen(target, (event) => {
    if (!carriesFiles(event)) return refuse(event)
    if (event.type === 'dragenter') {
      event.preventDefault()
      depth += 1
      if (depth === 1) enter?.(event)
    } else if (event.type === 'dragover') {
      event.preventDefault()
      event.dataTransfer.dropEffect = 'copy'
      over?.(event)
    } else if (event.type === 'dragleave') {
      depth = Math.max(0, depth - 1)
      if (depth === 0) leave?.(event)
    } else {
      event.preventDefault()
      depth = 0
      drop?.(event)
    }
  })
}
