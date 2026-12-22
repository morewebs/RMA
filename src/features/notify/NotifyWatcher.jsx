// Draws nothing. It turns what the console already knows about its chats into
// notifications, and says which chats this window is showing. One sits in the
// shell of each main window; a pop-out chat window only reports what it shows.

import { useEffect, useRef } from 'react'
import { harnessName } from '../../harness-names.js'
import { useConsole } from '../../state/console.jsx'
import { createFocusAnnouncer } from '../focus/announce.js'
import { watchFocus } from '../focus/focus-ipc.js'
import { BEAT_MS } from './looking.js'
import { isQuietHours, notify, presence, setChatOpener, settle } from './notify.js'
import { playCue } from '../sounds/sounds.js'
import { createSignalTracker, signalRows } from './signals.js'

/** `visible` is the ids of the chats on screen, joined by commas. */
export function useLookingPresence(visible) {
  useEffect(() => {
    presence.show(visible ? visible.split(',') : [])
    const read = () => (document.hidden || !document.hasFocus() ? presence.release() : presence.publish())
    window.addEventListener('focus', presence.publish)
    window.addEventListener('blur', presence.release)
    window.addEventListener('pagehide', presence.release)
    document.addEventListener('visibilitychange', read)
    const beat = setInterval(presence.publish, BEAT_MS)
    return () => {
      clearInterval(beat)
      window.removeEventListener('focus', presence.publish)
      window.removeEventListener('blur', presence.release)
      window.removeEventListener('pagehide', presence.release)
      document.removeEventListener('visibilitychange', read)
    }
  }, [visible])
}

export default function NotifyWatcher({ visible, onOpenChat }) {
  const { api, sessions, sessionsAnswered, chats, archived, devices, thisDevice } = useConsole()
  // Before the news effect, so a finish is judged against what is on screen now.
  useLookingPresence(visible)

  const open = useRef(onOpenChat)
  open.current = onOpenChat
  useEffect(() => setChatOpener((id) => open.current(id)), [])

  // Does nothing outside the desktop app's main window.
  useEffect(() => watchFocus(createFocusAnnouncer({ notify })), [])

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
      if (event.started) {
        if (!isQuietHours()) playCue('started').catch(() => {})
        continue
      }
      if (event.settle) {
        settle(event.settle)
        continue
      }
      const { kind, ...about } = event
      notify(kind, { ...about, from: harnessName(about.harness) })
    }
  }, [api, sessions, sessionsAnswered, chats, archived, devices, thisDevice])

  return null
}
