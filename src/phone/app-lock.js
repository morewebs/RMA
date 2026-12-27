// The app lock's switch in Settings. The lock itself is Kotlin
// (phone/AppLock.kt), so nothing the page does can open it.

import { useEffect, useState } from 'react'
import { hasTauri, isMobile } from '../platform.js'

async function ask(command, args) {
  const { invoke } = await import('@tauri-apps/api/core')
  return invoke(command, args)
}

/** `lock` is `{ available, on }`, or null where there is none to turn on. `tick` asks again. */
export function useAppLock(tick) {
  const [lock, setLock] = useState(null)
  const [pending, setPending] = useState(false)
  useEffect(() => {
    if (!hasTauri || !isMobile) return undefined
    let live = true
    // An iPhone has no such command yet.
    ask('phone_lock').catch(() => null).then((now) => { if (live) setLock(now) })
    return () => { live = false }
  }, [tick])
  const change = async () => {
    setPending(true)
    try {
      setLock(await ask('phone_set_lock', { on: !lock.on }))
    } catch {
      // It stays as it was, and the switch shows that.
    } finally {
      setPending(false)
    }
  }
  return { lock, pending, change }
}
