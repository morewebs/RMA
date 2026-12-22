// The island's shell commands. Settings, in the console's own webview, reads
// and writes the preferences; the island window reports its shape and state.

import { isPopoutChatWindow } from '../../chat-windows.js'
import { hasTauri, isMobile } from '../../platform.js'

export const WINDOW = 'ovl-island'
export const settingsAvailable = hasTauri && !isMobile && !isPopoutChatWindow()

export const DEFAULT_PREFS = Object.freeze({
  enabled: false, openOnHover: false, hideWhenFolded: false, foldAwayMinutes: 3, autoFoldSeconds: 15,
})

async function invoke(command, args) {
  const core = await import('@tauri-apps/api/core')
  return core.invoke(command, args)
}

export const readPrefs = () => invoke('island_prefs')
export const savePrefs = (patch) => invoke('island_set_prefs', { patch })

export const shell = {
  hello: () => invoke('island_hello'),
  setFolded: (folded, size) => invoke('island_set_folded', { folded, width: size.w, height: size.h }),
  setRect: (rect) => invoke('island_set_rect', { x: rect.x, y: rect.y, width: rect.w, height: rect.h }),
  fitZoom: (dpr) => invoke('island_fit_zoom', { dpr }),
  daemonInfo: () => invoke('daemon_info'),
}

/** Listens for one of the shell's events to this window; resolves to the disposer. */
export async function listenIsland(name, fn) {
  const { listen } = await import('@tauri-apps/api/event')
  return listen(name, ({ payload }) => fn(payload), { target: { kind: 'Webview', label: WINDOW } })
}
