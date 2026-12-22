// Draws nothing. It brings the Monday card to the corner of the main window at
// one of three moments: the chat list first answering, an App starting work, or
// the window coming back.

import { useEffect, useRef } from 'react'
import { useConsole } from '../../state/console.jsx'
import { isWaiting } from '../../needs-you.js'
import { hasTauri } from '../../platform.js'
import { t } from '../../i18n/index.js'
import { isQuietHours, notify, notifyStore } from '../notify/notify.js'
import { toastStore } from '../../toasts.js'
import { createRecapClient } from './client.js'
import { createRecapController, startedWork } from './recap-controller.js'
import RecapCard from './RecapCard.jsx'

function Card({ toast, dismiss }) {
  return <RecapCard {...toast.payload.recap} onDone={dismiss} />
}

export default function RecapHost() {
  const { api, sessions, sessionsAnswered, chats } = useConsole()
  const waiting = useRef(false)
  waiting.current = (sessions ?? []).some((session) => isWaiting(chats?.[session.id]?.status, session.status))
  const controller = useRef(null)
  const seen = useRef(new Map())

  useEffect(() => {
    if (!api?.ready) return undefined
    const client = createRecapClient(api)
    controller.current = createRecapController({
      client: {
        history: (since) => client.history(since),
        markShown: (week) => api.call('POST', '/recap/shown', { week }),
      },
      isQuiet: () => {
        const prefs = notifyStore.read()
        return !document.hidden && !waiting.current && !isQuietHours()
          && prefs.cards && prefs.kinds.recap.toast && !document.querySelector('.dv-modal-backdrop, .vp-backdrop')
      },
      show: ({ asked, summary, weekStart, prefs }) => {
        const payload = {
          recap: {
            summary,
            weekStart,
            hideProjects: prefs.hide_projects,
            onHideProjects: (hide) => client.setHideProjects(hide),
          },
        }
        const card = { title: t('Week in review'), sticky: true, render: Card }
        // Asked for by the person, so it is no notification and the switches
        // for those leave it alone.
        if (asked) return toastStore.push({ ...card, key: 'recap', payload })
        return notify('recap', { ...card, ...payload, sound: false, quietWhenLooking: false })
      },
    })
    seen.current = new Map()
    return () => { controller.current = null }
  }, [api])

  useEffect(() => {
    if (sessionsAnswered) controller.current?.check()
  }, [api, sessionsAnswered])

  useEffect(() => {
    if (sessionsAnswered && startedWork(seen.current, sessions)) controller.current?.check()
  }, [sessions, sessionsAnswered])

  useEffect(() => {
    const back = () => { if (!document.hidden) controller.current?.check() }
    document.addEventListener('visibilitychange', back)
    return () => document.removeEventListener('visibilitychange', back)
  }, [])

  // The tray's "Week in review", for a shell that sends it.
  useEffect(() => {
    if (!hasTauri) return undefined
    let dropped = false
    let unlisten = null
    import('@tauri-apps/api/event')
      .then(({ listen }) => listen('recap://open', () => controller.current?.open().catch(() => {})))
      .then((stop) => {
        if (dropped) stop()
        else unlisten = stop
      })
      .catch(() => {})
    return () => {
      dropped = true
      unlisten?.()
    }
  }, [])

  return null
}
