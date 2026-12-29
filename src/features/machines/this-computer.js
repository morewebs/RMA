// Whether RMA keeps running on this computer with its window closed: it starts
// at login and stays in the tray. The desktop shell owns both.

import { useCallback, useEffect, useState } from 'react'
import { hasTauri } from '../../pick-folder.js'
import { isMobile } from '../../platform.js'

export const canKeep = hasTauri && !isMobile

/** True or false, or null where the shell did not say. */
export async function readKept() {
  if (!canKeep) return null
  try {
    const [{ isEnabled }, { invoke }] = await Promise.all([
      import('@tauri-apps/plugin-autostart'),
      import('@tauri-apps/api/core'),
    ])
    const [login, tray] = await Promise.all([isEnabled(), invoke('tray_prefs')])
    return login === true && tray?.keep_running === true
  } catch {
    return null
  }
}

export async function setKept(on) {
  const [{ enable, disable }, { invoke }] = await Promise.all([
    import('@tauri-apps/plugin-autostart'),
    import('@tauri-apps/api/core'),
  ])
  if (on) {
    await enable()
    await invoke('set_tray_prefs', { keepRunning: true })
  } else {
    await disable()
  }
  return readKept()
}

export function useKept() {
  const [kept, set] = useState(null)
  useEffect(() => {
    let left = false
    readKept().then((value) => { if (!left) set(value) })
    return () => { left = true }
  }, [])
  const change = useCallback(async (on) => {
    const now = await setKept(on)
    set(now)
    return now
  }, [])
  return [kept, change]
}
