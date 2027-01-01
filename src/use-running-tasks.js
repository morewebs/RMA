// One chat's running tasks, asked from the machine that runs it. Nothing is
// kept from before: a new chat, a new process or a lost connection starts
// from an empty strip, and only the App's next word fills it.

import { useCallback, useEffect, useRef, useState } from 'react'
import { seg } from './shape.js'
import { askAgainIn, noteSeen, readSeen, readTasks, shownTasks } from './running-tasks.js'

const NONE = []

export function useRunningTasks(api, chatId, { status, working, prompt = null }) {
  const [read, setRead] = useState(null)
  const [selected, select] = useState(null)
  const [seen, setSeen] = useState(readSeen)
  const [asked, setAsked] = useState(0)
  const usable = Boolean(chatId && api?.ready && typeof api.call === 'function')
  const mine = usable && read?.chatId === chatId && read.api === api ? read : null
  const tasks = mine?.tasks ?? NONE
  const active = tasks.find((task) => task.id === selected)
  const open = Boolean(active)
  const again = askAgainIn({ working, tasks, open })
  const latest = useRef(null)
  latest.current = { again, open }

  useEffect(() => {
    if (!open) select(null)
  }, [open])

  // `again === null` ends the asking; a change of status, a new prompt (a short
  // turn can end before its status is heard), or an answer that
  // has something running, starts it.
  const asks = again !== null
  useEffect(() => {
    if (!usable) return undefined
    let live = true
    let timer = null
    const ask = async () => {
      timer = null
      // The initial read can be the only one for an idle chat. Defer it
      // until the window is visible rather than silently skipping it.
      if (document.hidden) {
        document.addEventListener('visibilitychange', ask, { once: true })
        return
      }
      try {
        const list = readTasks(await api.call('GET', `/sessions/${seg(chatId)}/tasks${latest.current.open ? '?output=true' : ''}`))
        if (!live) return
        setRead({ api, chatId, tasks: list ?? NONE, at: Date.now() })
      } catch {
        // An older computer has no such list, and one out of reach has
        // nothing to say now.
        if (!live) return
        setRead(null)
      }
      if (live && latest.current.again !== null) timer = setTimeout(ask, latest.current.again)
    }
    void ask()
    return () => {
      live = false
      document.removeEventListener('visibilitychange', ask)
      clearTimeout(timer)
    }
  }, [api, usable, chatId, status, prompt, asks, open, asked])

  const shown = shownTasks(tasks, { chatId, seen, held: selected })
  const failed = active?.failed
  useEffect(() => {
    if (failed) setSeen((now) => noteSeen(now, chatId, [{ id: selected, failed: true }]))
  }, [failed, selected, chatId])

  const stop = useCallback(async (taskId) => {
    await api.call('POST', `/sessions/${seg(chatId)}/tasks/${seg(taskId)}/stop`, {})
    setAsked((n) => n + 1)
  }, [api, chatId])

  return { tasks: shown, readAt: mine?.at ?? 0, active, select, stop }
}
