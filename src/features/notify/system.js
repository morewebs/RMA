// The system's own notifications: what tells a person who is in another app.
// Only the desktop's main window sends them (src-tauri/.../system_notify.rs).
// Pressing one opens its chat on Windows; on a Mac and Linux it only tells.

import { isPopoutChatWindow } from '../../chat-windows.js'
import { harnessName } from '../../harness-names.js'
import { hasTauri, isMobile } from '../../platform.js'

export const systemAvailable = hasTauri && !isMobile && !isPopoutChatWindow()

async function call(command, args) {
  const { invoke } = await import('@tauri-apps/api/core')
  return invoke(command, args)
}

/** What it says. In privacy mode the App stands in for the chat's own words. */
export function systemWords(said, hideNames) {
  const { payload } = said
  if (!hideNames || !payload.chatId) return { title: said.title, body: said.body }
  return { title: payload.harness ? harnessName(payload.harness) : 'RMA', body: said.heading }
}

export const showSystem = ({ key, title, body, chat = null }) => call('system_notify_show', { key, title, body, chat })

export function systemChannel(hideNames) {
  let count = 0
  return {
    deliver: (said) => showSystem({
      ...systemWords(said, hideNames()),
      key: said.key ?? `${said.kind}:${count += 1}`,
      chat: said.payload.chatId ?? null,
    }),
    retract: (key) => { call('system_notify_clear', { key }).catch(() => {}) },
  }
}

/** Hears a notification being pressed. Answers how to stop. */
export function onSystemOpen(open) {
  if (!systemAvailable) return () => {}
  let gone = false
  let stop = null
  import('@tauri-apps/api/event')
    .then(({ listen }) => listen('system-notify-open', ({ payload }) => open(payload), { target: { kind: 'Webview', label: 'main' } }))
    .then((dispose) => { if (gone) dispose(); else stop = dispose })
    .catch(() => {})
  return () => {
    gone = true
    stop?.()
  }
}
