import { useSyncExternalStore } from 'react'
import { loadSidebarStyle, storeSidebarStyle } from './sidebar-list.js'

const listeners = new Set()
let style = loadSidebarStyle()

function subscribe(listener) {
  listeners.add(listener)
  return () => listeners.delete(listener)
}

function choose(next) {
  if (style === next) return
  style = next
  storeSidebarStyle(next)
  for (const listener of listeners) listener()
}

export function useSidebarStyle() {
  return [useSyncExternalStore(subscribe, () => style), choose]
}
