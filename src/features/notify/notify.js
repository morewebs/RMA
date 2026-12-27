// The console's one notification path. Features import from here:
// notify('service', { title, body }), and docs/notifications.md has the rest.

import { toastStore } from '../../toasts.js'
import { isMobile } from '../../platform.js'
import { loadPrefs } from '../../settings.js'
import { playCue, soundStore, soundsPrimed } from '../sounds/sounds.js'
import { createNotifyBus } from './bus.js'
import { SHOWN_KEY, createPresence } from './looking.js'
import { createNotifyStore, moveSoundSwitches } from './prefs.js'
import { systemAvailable, systemChannel } from './system.js'

const win = typeof window === 'undefined' ? null : window
const doc = typeof document === 'undefined' ? null : document

const storage = (() => {
  try {
    return win?.localStorage ?? null
  } catch {
    return null
  }
})()

// A phone shows one app: what is on screen is in front, whatever has the keyboard.
const isFocused = () => Boolean(doc && !doc.hidden && (isMobile || doc.hasFocus()))

moveSoundSwitches(storage, soundStore)
export const notifyStore = createNotifyStore({ storage, events: win })

export const presence = createPresence({
  storage,
  owner: `${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}`,
  isFocused,
  isHidden: () => Boolean(doc?.hidden),
})
win?.addEventListener('storage', (event) => { if (event.key === SHOWN_KEY) presence.changed() })

const bus = createNotifyBus({ store: notifyStore, toasts: toastStore, play: playCue, canPlay: soundsPrimed, storage, isFocused, isOnScreen: presence.onScreen })
presence.onShown(bus.clearShown)
bus.registerLooking((_kind, payload) => Boolean(payload.chatId) && presence.sees(payload.chatId))
if (systemAvailable) bus.registerChannel('os', systemChannel(() => loadPrefs().privacy_mode))

export const {
  notify, settle, isLooking, isQuietHours, registerLooking, registerHold, registerChannel, hasChannel, onNotify,
} = bus

// The shell on screen says how a card opens its chat.
let opener = null
export const setChatOpener = (fn) => {
  opener = fn
  return () => { if (opener === fn) opener = null }
}
export const canOpenChat = () => Boolean(opener)
export const openChat = (chatId) => opener?.(chatId)
