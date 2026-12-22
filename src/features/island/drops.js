// The island takes no files. Its window leaves drag and drop to the webview,
// whose default for a dropped file or link is to open it, so every drag is
// refused here.

const EVENTS = ['dragenter', 'dragover', 'drop']

function refuse(event) {
  event.preventDefault()
  if (event.dataTransfer) event.dataTransfer.dropEffect = 'none'
}

/** Refuses drops on `target`; returns the undo. */
export function refuseDrops(target) {
  for (const type of EVENTS) target.addEventListener(type, refuse, { capture: true })
  return () => {
    for (const type of EVENTS) target.removeEventListener(type, refuse, { capture: true })
  }
}
