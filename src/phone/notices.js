// Android's notifications (phone/Notices.kt), for the page.

import { createLiveWork } from './live-work.js'

async function ask(command, args) {
  const { invoke } = await import('@tauri-apps/api/core')
  return invoke(command, args)
}

const listeners = new Set()

export const notices = {
  show: ({ key, title, body, chat = null, urgent = false }) => ask('phone_notice', { key, title, body, chat, urgent }),
  clear: (key) => ask('phone_clear_notice', { key }),
  /** True when Android lets RMA notify, after asking the person where it may. */
  allow: async () => Boolean((await ask('phone_ask_notices'))?.allowed),
  openSettings: () => ask('phone_notice_settings'),
  /** Kotlin calls this when a notification was pressed. */
  async collect() {
    if (!listeners.size) return
    const chat = (await ask('phone_pressed').catch(() => null))?.chat
    if (chat) for (const fn of [...listeners]) fn(chat)
  },
  /** Hears whose notification was pressed, also the one that opened RMA. */
  onOpen(fn) {
    listeners.add(fn)
    notices.collect()
    return () => listeners.delete(fn)
  },
}

/** `wanted` says whether the person has notifications on. */
export function followWork(wanted) {
  let asked = false
  return createLiveWork((line, first) => {
    if (first && !asked && wanted()) {
      // The first chat at work is what there is to follow, so ask here. Android
      // itself remembers a no.
      asked = true
      notices.allow().catch(() => {})
    }
    ask('phone_work', wanted() ? line : { ...line, count: 0 }).catch(() => {})
  })
}
