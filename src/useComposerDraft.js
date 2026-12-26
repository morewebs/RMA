import { useCallback, useEffect, useLayoutEffect, useRef, useSyncExternalStore } from 'react'
import { composerDrafts } from './composer-drafts.js'
import { outbox } from './outbox.js'

export function useComposerDraft(key) {
  const read = useCallback(() => composerDrafts.read(key), [key])
  const text = useSyncExternalStore(composerDrafts.subscribe, read, read)
  const setText = useCallback(value => composerDrafts.write(key, value), [key])
  return [text, setText]
}

/// The messages this box sent that are not settled yet, oldest first.
export function useOutbox(key) {
  const read = useCallback(() => outbox.list(key), [key])
  return useSyncExternalStore(outbox.subscribe, read, read)
}

/// Holds a sent message until the view is ready for it. Enter pressed while an
/// account or a setting is still on its way counts: the message leaves the box
/// and goes once that is there. `why` is what stops it by then, and `closed`
/// what stops it when the view goes first; without one it goes all the same.
export function useSettled({ settling, why = null, closed = null }) {
  const now = useRef(null)
  now.current = { settling, why }
  const waiting = useRef([])
  const release = (gone) => { for (const go of waiting.current.splice(0)) go(gone) }
  useLayoutEffect(() => { if (!settling) release(null) })
  useEffect(() => () => release(closed), [closed])
  return useCallback(async () => {
    const gone = now.current.settling ? await new Promise((go) => waiting.current.push(go)) : null
    const stopped = gone ?? (now.current.settling ? null : now.current.why)
    if (stopped) throw Object.assign(new Error(stopped), { again: true })
  }, [])
}
