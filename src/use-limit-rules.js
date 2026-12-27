import { useCallback, useEffect, useMemo, useState } from 'react'

const LOOK_AGAIN_MS = 15_000

/// What this computer does by itself when an App hits a limit. `saved` is null
/// until it answers, and stays null with an RMA that does not know limits.
export function useLimitRules(api) {
  const [saved, setSaved] = useState(null)
  const read = useCallback(async (signal) => {
    if (!api?.ready) return
    try {
      const found = await api.limitRules({ signal })
      if (!signal?.aborted && Array.isArray(found?.rules)) setSaved({ rules: found.rules, switches: found.switches ?? {} })
    } catch { /* what was read before stays, and the next look may answer */ }
  }, [api])
  useEffect(() => {
    setSaved(null)
    const controller = new AbortController()
    const look = () => { if (!document.hidden) void read(controller.signal) }
    look()
    const timer = setInterval(look, LOOK_AGAIN_MS)
    return () => {
      controller.abort()
      clearInterval(timer)
    }
  }, [read])
  return useMemo(() => {
    const then = (change) => async (...args) => {
      const result = await change(...args)
      await read()
      return result
    }
    return {
      saved,
      save: then((rule) => api.saveLimitRule(rule)),
      test: (rule) => api.testLimitRule(rule),
      remove: then((id) => api.removeLimitRule(id)),
      enable: then((id, enabled) => api.setLimitRuleEnabled(id, enabled)),
      setSwitch: then((from, to) => api.setLimitSwitch(from, to)),
    }
  }, [api, read, saved])
}
