// The one path from "something happened" to a card, a cue and whatever else
// can carry it. Quiet hours, pause and "already looking" are decided here, so
// every surface agrees. docs/notifications.md is the contract.

import { t } from '../../i18n/index.js'
import { harnessName } from '../../harness-names.js'
import { SERVICE_TONES, cueFor, kindById } from './kinds.js'
import { isQuietAt } from './prefs.js'

export const CHANNELS = Object.freeze(['os', 'island', 'push'])
export const CLAIMS_KEY = 'openremote-notify-claims'
const CLAIMS_KEPT = 100
const KEYS_KEPT = 1000
// Many chats ending in one beat ring once: the same cue again this soon adds
// loudness, not news.
export const BURST_MS = 400

const PHASES = { work: () => t('Work'), rest: () => t('Rest') }

function cardWords(kind, payload) {
  const heading = t(kind.words)
  const phase = kind.id === 'focus' && Object.hasOwn(PHASES, payload.phase ?? '') ? PHASES[payload.phase]() : ''
  return {
    heading,
    title: payload.title || heading,
    body: payload.body || payload.line || phase || (payload.title ? heading : ''),
  }
}

export function createNotifyBus({
  store,
  toasts,
  play,
  storage = null,
  isFocused = () => false,
  isOnScreen = () => false,
  canPlay = () => true,
  now = () => new Date(),
}) {
  const channels = new Map()
  const looking = new Set()
  const holds = new Set()
  const listeners = new Set()
  const told = new Set()
  const rang = new Map()

  const add = (set, value) => {
    set.add(value)
    return () => set.delete(value)
  }
  const safely = (fn, fallback) => {
    try {
      return fn()
    } catch (error) {
      console.error('RMA: a notification handler failed', error)
      return fallback
    }
  }

  // Another window of this console may have heard the same event: the first to
  // claim it makes the noise. A storage that cannot answer lets it through.
  function claim(name) {
    try {
      const claimed = JSON.parse(storage?.getItem(CLAIMS_KEY) ?? '[]')
      const list = Array.isArray(claimed) ? claimed : []
      if (list.includes(name)) return false
      storage?.setItem(CLAIMS_KEY, JSON.stringify([...list, name].slice(-CLAIMS_KEPT)))
    } catch {
      return true
    }
    return true
  }

  // True once per burst. A window whose audio is still locked claims nothing,
  // so another window that can play still does.
  function mayRing(name, key) {
    const at = now().getTime()
    if (at - (rang.get(name) ?? -Infinity) < BURST_MS) return false
    if (key != null && canPlay() && !claim(`sound:${key}`)) return false
    rang.set(name, at)
    return true
  }

  const isLooking = (kind, payload = {}) =>
    payload.quietWhenLooking !== false && [...looking].some((fn) => safely(() => fn(kind, payload), false))

  const isQuietHours = () => isQuietAt(store.read().quiet, now())

  function notify(kindId, payload = {}) {
    const kind = kindById(kindId)
    if (!kind) {
      console.warn(`RMA: no such notification kind: ${kindId}`)
      return { delivered: false, reason: 'unknown' }
    }
    const key = payload.key ?? null
    if (key != null) {
      if (told.has(key)) return { delivered: false, reason: 'duplicate' }
      told.add(key)
      if (told.size > KEYS_KEPT) told.delete(told.values().next().value)
    }

    const prefs = store.read()
    const wanted = prefs.kinds[kind.id]
    const seen = payload.looking === true || isLooking(kind.id, payload)
    const quietHours = isQuietHours()
    const held = [...holds].some((fn) => safely(() => fn(kind.id, payload), false))
    const hushed = quietHours && !kind.request
    const skipped = Array.isArray(payload.quiet) ? payload.quiet : []
    const { heading, title, body } = cardWords(kind, payload)
    const said = {
      kind: kind.id, key, payload, heading, title, body,
      urgent: kind.request, silent: hushed, quietHours, looking: seen, focused: isFocused(),
    }
    for (const listener of [...listeners]) safely(() => listener(said))
    if (seen && kind.seenQuiets) return { delivered: false, reason: 'looking' }

    let id = null
    // A chat on screen, in any pane or window, already shows what happened.
    const inView = payload.quietWhenLooking !== false && payload.chatId != null && safely(() => isOnScreen(payload.chatId), false)
    if (prefs.cards && wanted.toast && !seen && !inView && payload.toast !== false && !skipped.includes('toast')) {
      id = toasts.push({
        source: 'notify',
        kind: kind.id,
        key: key ?? (kind.id === 'recap' ? 'recap' : null),
        title,
        body,
        from: payload.from ?? (payload.harness ? harnessName(payload.harness) : ''),
        tone: (kind.id === 'service' ? SERVICE_TONES[payload.tone]?.tone : null) ?? kind.tone,
        sticky: payload.sticky ?? kind.request,
        duration: payload.duration ?? kind.duration,
        urgent: kind.request,
        chatId: payload.chatId ?? null,
        actions: payload.actions ?? null,
        render: payload.render ?? null,
        payload,
      })
    }

    let cue = null
    const name = cueFor(kind.id, payload)
    if (name && payload.sound !== false && !skipped.includes('sound')
      && !held && !hushed && mayRing(name, key)) {
      cue = name
      safely(() => play(name))?.catch?.(() => {})
    }

    for (const [channel, adapter] of channels) {
      if (!wanted[channel] || skipped.includes(channel)) continue
      // The system notification is for a window nobody is in.
      if (channel === 'os' && (!prefs.system || seen || said.focused || (key != null && !claim(`os:${key}`)))) continue
      if (channel === 'island' && (held || hushed)) continue
      if (channel === 'push' && payload.practice) continue
      safely(() => adapter.deliver(said))?.catch?.((error) => console.error('RMA: a notification channel failed', error))
    }
    return { delivered: true, reason: null, id, cue }
  }

  /** The thing was answered or went away: take back whatever still shows it. */
  function settle(key) {
    toasts.dismissKey(key)
    for (const adapter of channels.values()) safely(() => adapter.retract?.(key))
  }

  /** Chats came on screen: their cards have nothing left to say. */
  function clearShown(onScreen) {
    toasts.clear((toast) => toast.source === 'notify' && toast.chatId != null
      && toast.payload?.quietWhenLooking !== false && onScreen(toast.chatId))
  }

  // Switching cards off takes the ones on screen with it. Notes a plugin or a
  // feature put in the stack itself are not the bus's to remove.
  store.subscribe(() => { if (!store.read().cards) toasts.clear((toast) => toast.source === 'notify') })

  return {
    notify,
    settle,
    clearShown,
    isLooking,
    isQuietHours,
    registerLooking: (fn) => add(looking, fn),
    registerHold: (fn) => add(holds, fn),
    onNotify: (fn) => add(listeners, fn),
    registerChannel(channel, adapter) {
      if (!CHANNELS.includes(channel)) throw new Error(`Unknown notification channel: ${channel}`)
      channels.set(channel, adapter)
      return () => { if (channels.get(channel) === adapter) channels.delete(channel) }
    },
    hasChannel: (channel) => channels.has(channel),
  }
}
