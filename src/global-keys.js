// Desktop features may opt into native shortcuts. Browsers and phones never
// invoke these commands. No listener exists until an owner subscribes.
import { hasTauri, isMobile } from './platform.js'
import { inAppGlobalConflicts } from './shortcuts.js'

async function call(command, args) {
  if (!hasTauri || isMobile) return null
  const { getCurrentWebview } = await import('@tauri-apps/api/webview')
  if (getCurrentWebview().label !== 'main') return null
  const { invoke } = await import('@tauri-apps/api/core')
  return invoke(command, args)
}

export const globalKeysReport = () => call('global_keys_report')
export const globalKeysHandlers = (ids, overrides, mac) =>
  call('global_keys_handlers', { ids, inApp: inAppGlobalConflicts(overrides, mac) })
export const globalKeysSave = (id, keys, enabled) =>
  call('global_keys_save', { id, keys, enabled })
export const globalKeysReset = () => call('global_keys_reset')
export const globalKeysSuspend = (on) => call('global_keys_suspend', { on })

export async function onGlobalKey(handler) {
  if (!hasTauri || isMobile) return () => {}
  const { getCurrentWebview } = await import('@tauri-apps/api/webview')
  const view = getCurrentWebview()
  if (view.label !== 'main') return () => {}
  return view.listen('global-key', ({ payload }) => {
    if (typeof payload?.id === 'string') handler(payload.id)
  })
}
