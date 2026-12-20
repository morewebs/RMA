import { isPopoutChatWindow } from '../../chat-windows.js'
import { hasTauri, isMobile } from '../../platform.js'

export const focusAvailable = hasTauri && !isMobile && !isPopoutChatWindow()

async function call(command, args) {
  if (!focusAvailable) return null
  const { invoke } = await import('@tauri-apps/api/core')
  return invoke(command, args)
}

// Replies and events carry the same snapshot, including a separate noticeId
// for consumers that must act only once per phase entry.
export const focusCommands = {
  read: () => call('focus_state'),
  start: () => call('focus_start'),
  pause: () => call('focus_pause'),
  resume: () => call('focus_resume'),
  stop: () => call('focus_stop'),
  set: ({ enabled, workMinutes, restMinutes }) => call('focus_set', { enabled, workMinutes, restMinutes }),
}

// Listen before reading so a phase change cannot slip between the two. A
// late reply cannot replace a newer event, and a mounted view owns its listener.
export function watchFocus(onState, onError) {
  if (!focusAvailable) return () => {}
  let closed = false
  let unlisten
  let revision = -1
  const receive = (snapshot) => {
    if (!closed && snapshot && snapshot.revision > revision) {
      revision = snapshot.revision
      onState(snapshot)
    }
  }
  async function connect() {
    const { listen } = await import('@tauri-apps/api/event')
    if (closed) return
    const dispose = await listen('focus-changed', ({ payload }) => receive(payload), {
      target: { kind: 'Webview', label: 'main' },
    })
    if (closed) {
      await dispose()
      return
    }
    unlisten = dispose
    receive(await focusCommands.read())
  }
  connect().catch((err) => { if (!closed) onError?.(err) })
  return () => {
    closed = true
    unlisten?.().catch(() => {})
  }
}
