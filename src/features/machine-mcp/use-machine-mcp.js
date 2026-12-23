// The page's live state: read every few seconds while somebody can see it,
// and at once after anything they do.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { consoleError } from '../../error-copy.js'
import { createMachineMcpClient } from './client.js'
import { useKeepPlace } from './keep-place.js'
import { ACTIVITY_PAGE, foldActivity, foldTasks, mergeEntry, problem, signedInSince, signInEnded } from './view.js'

const BEAT = 3000

/** `signIns` is the daemon's count of finished account sign-ins. */
export function useMachineMcp(api, rootRef, listRef, signIns) {
  const client = useMemo(() => createMachineMcpClient(api), [api])
  const hold = useKeepPlace(rootRef)
  const [page, setPage] = useState({ state: null, tasks: [], activity: [], waiting: 0, now: Date.now(), error: null })
  const [busy, setBusy] = useState(null)
  const [note, setNote] = useState(null)
  const [refused, setRefused] = useState(null)
  const limit = useRef(ACTIVITY_PAGE)
  const open = useRef(new Set())
  const latest = useRef(null)
  const lock = useRef(false)
  const revision = useRef(signIns)
  useEffect(() => { revision.current = signIns }, [signIns])
  const settled = useRef(false)
  // Only the newest read may draw, so an answer from before an action never
  // puts the old state back.
  const turn = useRef(0)

  const reading = useCallback(() => {
    const element = listRef.current
    return Boolean(element) && (open.current.size > 0 || element.matches(':hover') || element.querySelector(':focus-visible') != null)
  }, [listRef])

  const refresh = useCallback(async (signal) => {
    if (!api?.ready) return
    const mine = ++turn.current
    try {
      const state = await client.read({ limit: limit.current, signal })
      if (mine !== turn.current || signal?.aborted) return
      latest.current = state
      hold()
      const now = Date.now()
      const onTasks = rootRef.current?.querySelector('[data-keep^="task-"]:is(:hover, :focus-within)') != null
      setPage((page) => {
        const { shown, waiting } = foldActivity(page.activity, state.activity, reading())
        // Switching off takes the commands that ended away with the rest.
        const tasks = page.state?.enabled && !state.enabled ? [] : page.tasks
        return { state, tasks: foldTasks(tasks, state.tasks, now, onTasks), activity: shown, waiting, now, error: null }
      })
    } catch (error) {
      if (mine !== turn.current || signal?.aborted) return
      setPage((page) => ({ ...page, now: Date.now(), error: problem(error) }))
    }
  }, [api, client, hold, reading, rootRef])

  useEffect(() => {
    const root = rootRef.current
    if (!root) return undefined
    const stop = new AbortController()
    let timer
    let onScreen = false
    let running = false
    const beat = async () => {
      if (running || stop.signal.aborted || !onScreen || document.visibilityState !== 'visible') return
      running = true
      // An action reads for itself when it ends.
      if (!lock.current) await refresh(stop.signal)
      running = false
      clearTimeout(timer)
      timer = setTimeout(beat, BEAT)
    }
    const wake = () => { clearTimeout(timer); void beat() }
    // Settings keeps every tab mounted and hides the others.
    const observer = new IntersectionObserver((entries) => {
      const seen = entries[entries.length - 1].isIntersecting
      if (seen === onScreen) return
      onScreen = seen
      if (seen) wake()
      else clearTimeout(timer)
    })
    observer.observe(root)
    document.addEventListener('visibilitychange', wake)
    return () => {
      stop.abort()
      clearTimeout(timer)
      observer.disconnect()
      document.removeEventListener('visibilitychange', wake)
    }
  }, [refresh, rootRef])

  // Rows drawn from here on are new to the person looking.
  const loaded = page.state != null
  useEffect(() => { settled.current = loaded }, [loaded])

  /** Runs one action at a time; resolves to its error, or null. */
  const act = useCallback(async (key, at, work, done) => {
    if (lock.current) return consoleError('the last change is still being made')
    lock.current = true
    setBusy(key)
    setNote(null)
    let failure = null
    // A sign-in that finishes while this runs is newer than its refusal.
    const before = revision.current
    try {
      await work(client)
      if (done) setNote({ at, text: done })
    } catch (error) {
      failure = error
      const refusal = error?.code === 'signed_out' ? { at: Date.now(), revision: before } : null
      if (refusal) setRefused(refusal)
      if (at) setNote({ at, text: problem(error), bad: true, refusal })
    }
    await refresh()
    lock.current = false
    setBusy(null)
    return failure
  }, [client, refresh])

  const updateEntry = useCallback((entry) => {
    setPage((page) => ({ ...page, activity: mergeEntry(page.activity, entry) }))
  }, [])

  return {
    ...page, busy, client,
    // Asking for a sign-in is out of date once there was one.
    note: signedInSince(note?.refusal, signIns) ? null : note,
    act, refresh, settled,
    signInEnded: signInEnded(page.state, refused, page.now, signIns),
    latest: () => latest.current,
    say: (at, text) => setNote({ at, text, bad: true }),
    clearNote: () => setNote(null),
    /** Puts a freshly read entry in its row, which the list may be too short to reach. */
    updateEntry,
    showNew: () => {
      const incoming = latest.current?.activity
      if (incoming) setPage((page) => ({ ...page, activity: incoming, waiting: 0 }))
    },
    showOlder: (most) => { limit.current = most; return refresh() },
    setOpen: (id, on) => { if (on) open.current.add(id); else open.current.delete(id) },
  }
}
