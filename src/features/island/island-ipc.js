// The island's shell commands. Settings, in the console's own webview, reads
// and writes the preferences; the island window reports its shape and state.

import { isPopoutChatWindow } from '../../chat-windows.js'
import { hasTauri, isMobile } from '../../platform.js'

export const WINDOW = 'ovl-island'
export const settingsAvailable = hasTauri && !isMobile && !isPopoutChatWindow()

export const DEFAULT_PREFS = Object.freeze({
  enabled: false, openOnHover: false, foldAwayMinutes: 3, autoFoldSeconds: 15,
  foldedStyle: 'companion', compactClock: false, display: 'primary', clickOpens: false,
  mainApp: 'app:claude', slots: [], slotColours: {},
  usageOpen: [], usageCompact: false, usageApp: 'claude', usageTray: false, position: 'top',
})

async function invoke(command, args) {
  const core = await import('@tauri-apps/api/core')
  return core.invoke(command, args)
}

export const readPrefs = () => invoke('island_prefs')
export const listDisplays = () => invoke('island_list_displays')
/** The open-island shortcut, heard by the console: the island opens or folds. */
export const toggleIsland = () => invoke('island_toggle')
/** The New chat shortcut: the island opens on that card. */
export const openNewChat = () => invoke('island_new_chat')
export const savePrefs = (patch) => invoke('island_set_prefs', { patch })

export const shell = {
  hello: () => invoke('island_hello'),
  setFolded: (folded, size) => invoke('island_set_folded', { folded, width: size.w, height: size.h }),
  setRect: (rect) => invoke('island_set_rect', { x: rect.x, y: rect.y, width: rect.w, height: rect.h }),
  fitZoom: (dpr) => invoke('island_fit_zoom', { dpr }),
  daemonInfo: () => invoke('daemon_info'),
  focus: (focused) => invoke('island_focus', { focused }),
  openChat: (chatId, popout) => invoke('island_open_chat', { chatId, popout }),
  openSettings: () => invoke('island_open_settings'),
  setAutoFold: (seconds) => invoke('island_set_auto_fold', { seconds }),
  pickFile: () => invoke('island_pick_file'),
  takeFile: (path) => invoke('island_take_file', { path }),
  readFile: (token) => invoke('island_read_file', { token }),
  fileToChat: (chatId, token) => invoke('island_file_to_chat', { chatId, token }),
  runInTerminal: (app, folder, prompt) => invoke('island_run_in_terminal', { app, folder, prompt }),
  trayUsage: (lines) => invoke('island_tray_usage', { lines }),
  mail: (token, { to, subject, body }) => invoke('island_mail', { token, to, subject, body }),
}

/** Listens for one of the shell's events to this window; resolves to the disposer. */
export async function listenIsland(name, fn) {
  const { listen } = await import('@tauri-apps/api/event')
  return listen(name, ({ payload }) => fn(payload), { target: { kind: 'Webview', label: WINDOW } })
}
