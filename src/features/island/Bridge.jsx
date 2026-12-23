// The console's side of the island: it hears the desktop-wide shortcut, which
// only the console's webview is told about, and opens the island's settings
// when the island asks.

import { useEffect, useRef } from 'react'
import { globalKeysHandlers, onGlobalKey } from '../../global-keys.js'
import { useKeyboard } from '../../keyboard.jsx'
import { openNewChat, settingsAvailable, toggleIsland } from './island-ipc.js'

const mac = typeof navigator !== 'undefined' && /Mac/i.test(navigator.platform)

export default function IslandBridge({ onOpenSettings }) {
  const overrides = useKeyboard()?.overrides
  const open = useRef(onOpenSettings)
  open.current = onOpenSettings

  useEffect(() => {
    if (!settingsAvailable) return
    globalKeysHandlers(['island-toggle', 'island-new'], overrides, mac).catch((error) => console.error('RMA: the island shortcut', error))
  }, [overrides])

  useEffect(() => {
    if (!settingsAvailable) return undefined
    let gone = false
    const disposers = []
    const keep = (dispose) => (gone ? dispose() : disposers.push(dispose))
    onGlobalKey((id) => {
      if (id === 'island-toggle') toggleIsland().catch(() => {})
      if (id === 'island-new') openNewChat().catch(() => {})
    }).then(keep)
    import('@tauri-apps/api/event')
      .then(({ listen }) => listen('island:open-settings', () => open.current()))
      .then(keep)
      .catch(() => {})
    return () => {
      gone = true
      for (const dispose of disposers) dispose()
    }
  }, [])

  return null
}
