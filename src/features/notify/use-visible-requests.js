import { useEffect } from 'react'
import { visibleRequests } from './waiting.js'

// Scrolling, a short pane or a long queue can put a request out of sight.
// Only suppress its title-bar shortcut while the row is actually readable.
export function useVisibleRequests(list, open, requestKey) {
  useEffect(() => {
    const root = list.current
    if (!open || !root || !requestKey || typeof IntersectionObserver === 'undefined') return
    const shown = new Set()
    const observer = new IntersectionObserver(entries => {
      for (const entry of entries) {
        const id = entry.target.dataset.attentionRow
        if (entry.intersectionRatio >= 0.75) shown.add(id)
        else shown.delete(id)
      }
      visibleRequests.set([...shown])
    }, { root, threshold: 0.75 })
    for (const row of root.querySelectorAll('[data-attention-row]')) observer.observe(row)
    return () => {
      observer.disconnect()
      visibleRequests.set([])
    }
  }, [list, open, requestKey])
}
