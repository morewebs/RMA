import { useEffect, useRef } from 'react'
import { HERE, createLowTracker } from './low-limits.js'

const EVERY_MS = 5 * 60_000

/** Reads the limits of the computers in `working` now and then, and tells of one that runs low. */
export function useLowLimits(apiFor, working, tell) {
  const tracker = useRef(null)
  tracker.current ??= createLowTracker()
  const readAt = useRef(new Map())
  const say = useRef(tell)
  say.current = tell

  useEffect(() => {
    if (working === null) return undefined
    const controller = new AbortController()
    const timers = working.split(',').map((device) => {
      const read = async () => {
        readAt.current.set(device, Date.now())
        try {
          const data = await apiFor(device === HERE ? null : device).call('GET', '/app-usage', null, { signal: controller.signal, timeoutMs: 25_000 })
          if (controller.signal.aborted || !Array.isArray(data?.accounts)) return
          for (const event of tracker.current.observe(device, data.accounts)) say.current(event)
        } catch {
          // The next read is soon enough, but one that was cut off does not count.
          if (controller.signal.aborted) readAt.current.delete(device)
        }
      }
      // Chats start and stop often. The time since the last read still counts.
      const wait = Math.max(0, (readAt.current.get(device) ?? 0) + EVERY_MS - Date.now())
      const timer = { id: 0 }
      const run = () => {
        void read()
        timer.id = setTimeout(run, EVERY_MS)
      }
      timer.id = setTimeout(run, wait)
      return timer
    })
    return () => {
      controller.abort()
      for (const timer of timers) clearTimeout(timer.id)
    }
  }, [apiFor, working])
}
