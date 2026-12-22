// "Take me to Week in review": Metrics opens and the section scrolls into view.

import { openPopup } from '../../popups.js'

export function createOpenRequest(show) {
  let pending = false
  const listeners = new Set()
  return {
    open() {
      pending = true
      show()
      for (const listener of [...listeners]) listener()
    },
    take() {
      const was = pending
      pending = false
      return was
    },
    on(listener) {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
  }
}

export const weekReviewRequest = createOpenRequest(() => openPopup('metrics'))
