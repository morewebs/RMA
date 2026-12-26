// Draws nothing. It turns what the console already knows about its chats into
// notifications, and says which chats this window is showing. One sits in the
// shell of each main window; a pop-out chat window only reports what it shows.

import { useEffect, useRef } from 'react'
import { harnessName } from '../../harness-names.js'
import { useConsole } from '../../state/console.jsx'
import { BEAT_MS } from './looking.js'
import { notify, presence, setChatOpener, settle } from './notify.js'
import { createSignalTracker, signalRows } from './signals.js'
import { onSystemOpen } from './system.js'

// Long enough to read. The request itself stays in "Needs you".
const REQUEST_CARD_MS = 10_000

/** `visible` is the ids of the chats on screen, joined by commas. */
export function useLookingPresence(visible) {
  useEffect(() => {
    presence.show(visible ? visible.split(',') : [])
    const read = () => {
      if (document.hidden || !document.hasFocus()) presence.release()
      presence.publish()
    }
    window.addEventListener('focus', presence.publish)
    window.addEventListener('blur', presence.release)
    window.addEventListener('pagehide', presence.leave)
    document.addEventListener('visibilitychange', read)
    const beat = setInterval(presence.publish, BEAT_MS)
    return () => {
      clearInterval(beat)
      window.removeEventListener('focus', presence.publish)
      window.removeEventListener('blur', presence.release)
      window.removeEventListener('pagehide', presence.leave)
      document.removeEventListener('visibilitychange', read)
    }
  }, [visible])
}

/** `marked`: the shell has a title bar or sidebar that keeps count of what waits. */
export default function NotifyWatcher({ visible, onOpenChat, marked = false }) {
  const { api, sessions, sessionsAnswered, chats, archived, devices, thisDevice } = useConsole()
  // Before the news effect, so a finish is judged against what is on screen now.
  useLookingPresence(visible)

  const counted = useRef(marked)
  counted.current = marked
  const open = useRef(onOpenChat)
  open.current = onOpenChat
  useEffect(() => setChatOpener((id) => open.current(id)), [])
  useEffect(() => onSystemOpen((id) => open.current(id)), [])

  const tracker = useRef(null)
  tracker.current ??= createSignalTracker()
  const source = useRef(api)

  useEffect(() => {
    // Another daemon, or one that has not listed its chats yet: what it says
    // first is the picture, not news.
    if (source.current !== api || !sessionsAnswered) {
      source.current = api
      tracker.current.reset()
      if (!sessionsAnswered) return
    }
    const rows = signalRows({ sessions, chats, archived, devices, thisDevice })
    for (const event of tracker.current.observe(rows)) {
      if (event.settle) {
        settle(event.settle)
        continue
      }
      const { kind, ...about } = event
      const request = kind === 'approval' || kind === 'question'
      notify(kind, {
        ...about,
        from: harnessName(about.harness),
        ...(request && counted.current && { sticky: false, duration: REQUEST_CARD_MS }),
      })
    }
  }, [api, sessions, sessionsAnswered, chats, archived, devices, thisDevice])

  return null
}
