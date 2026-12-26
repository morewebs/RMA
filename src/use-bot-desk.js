// What the Bots place keeps on this console and reads from its machines: which
// conversation each bot is on, what was already seen, the last line of each
// conversation, and the names bots go by outside Bots. Every rule is in
// bot-chats.js and bot-names.js; these hooks only hold and fetch.

import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react'
import { botOf, lastLine, normalizePlaces, ownerBot, withPlace } from './bot-chats.js'
import { botNames, botsOn, machineKey, machineOf, rememberBots, setOwnDevice, subscribeBotNames } from './bot-names.js'
import { createBotsClient } from './bots.js'
import { attentionForSession } from './needs-you.js'
import { isActive } from './status-words.js'
import { normalizeSeen, recordSeen, seedSeen } from './unread.js'

/// A record in local storage that every part of the window shares.
function stored(key, normalize) {
  const listeners = new Set()
  let value = null
  const get = () => {
    if (value) return value
    try {
      value = normalize(JSON.parse(localStorage.getItem(key) ?? 'null'))
    } catch {
      value = normalize(null)
    }
    return value
  }
  const set = (next) => {
    if (next === get()) return
    value = next
    try {
      localStorage.setItem(key, JSON.stringify(next))
    } catch {
      /* storage unavailable: kept for this window */
    }
    for (const listener of listeners) listener()
  }
  const subscribe = (listener) => {
    listeners.add(listener)
    return () => listeners.delete(listener)
  }
  return { get, set, use: () => useSyncExternalStore(subscribe, get, get) }
}

const places = stored('openremote-bot-places', normalizePlaces)
const seen = stored('openremote-bot-seen', normalizeSeen)

const LINES_KEPT = 200
const lines = stored('openremote-bot-lines', (raw) => {
  const kept = raw && typeof raw === 'object' && !Array.isArray(raw) ? raw : {}
  return Object.fromEntries(Object.entries(kept)
    .filter(([, line]) => typeof line?.text === 'string' && Number.isFinite(line.at)).slice(-LINES_KEPT))
})

export function useBotPlaces() {
  const all = places.use()
  const keep = useCallback((machine, patch) => places.set(withPlace(places.get(), machine, patch)), [])
  return [all, keep]
}

export const placeOf = (machine, key) => places.get()[machine]?.chats?.[key] ?? null

/// A chat as the marks read it: its live state first, the poll's otherwise.
export function chatRow(session, chat) {
  return {
    id: session.id,
    updatedAt: chat ? Math.max(session.updated_at ?? 0, chat.updated_at ?? 0) : session.updated_at,
    liveStatus: chat?.status ?? null,
    polledStatus: session.status,
    attention: attentionForSession(session, chat),
  }
}

/// What this console has seen of the bots' chats. A chat it never listed
/// starts as seen, so nothing arrives as unread on the first day.
export function useBotSeen(rows) {
  const record = seen.use()
  useEffect(() => seen.set(seedSeen(seen.get(), rows)), [rows])
  return record
}

export function markBotSeen(rows) {
  seen.set(rows.reduce((next, row) => recordSeen(next, row.id, row.updatedAt), seen.get()))
}

/// The last line of each of `sessions`, from the open transcript when there is
/// one, else read once from the chat's log each time it comes to rest.
export function useLastLines(sessions, chats, apiFor, thisDevice) {
  const kept = lines.use()
  const asking = useRef(new Set())
  const wanted = sessions.filter((session) => {
    const line = kept[session.id]
    return !lastLine(chats[session.id]?.timeline) && (!line || (line.at < session.updated_at && !isActive(session.status)))
  })
  const key = wanted.map((session) => `${session.id}:${session.updated_at}`).join(',')
  useEffect(() => {
    for (const session of wanted) {
      const once = `${session.id}:${session.updated_at}`
      if (asking.current.has(once)) continue
      const api = apiFor(session.executor && session.executor !== thisDevice ? session.executor : null)
      if (!api?.ready || typeof api.call !== 'function') continue
      asking.current.add(once)
      api.call('GET', `/sessions/${encodeURIComponent(session.id)}/history?limit=40&readable=true`).then((page) => {
        const text = lastLine(page?.events) || lines.get()[session.id]?.text || ''
        lines.set({ ...lines.get(), [session.id]: { at: session.updated_at, text } })
      }).catch(() => asking.current.delete(once))
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, apiFor, thisDevice])
  return (id) => lastLine(chats[id]?.timeline) || kept[id]?.text || ''
}

const READ_AGAIN = 15_000

/// The names and open questions of the bots whose chats are in the list, kept
/// for every surface outside Bots. Reads a machine's bots when one of its chats
/// names a bot not known yet, and again after its bots' chats move.
export function useBotNames({ sessions, apiFor, thisDevice, ready }) {
  const known = useSyncExternalStore(subscribeBotNames, botNames, botNames)
  setOwnDevice(thisDevice)
  const read = useRef(new Map())
  const machines = useMemo(() => {
    const out = new Map()
    for (const session of sessions ?? []) {
      if (!botOf(session)) continue
      const key = machineOf(session)
      const at = out.get(key) ?? { device: session.executor && session.executor !== thisDevice ? session.executor : null, stamp: 0, ids: new Set() }
      at.stamp = Math.max(at.stamp, session.updated_at ?? 0)
      at.ids.add(botOf(session))
      out.set(key, at)
    }
    return out
  }, [sessions, thisDevice])
  const [tick, setTick] = useState(0)
  useEffect(() => {
    if (!ready) return undefined
    let timer = null
    for (const [key, { device, stamp, ids }] of machines) {
      const last = read.current.get(key)
      const strange = [...ids].some((id) => !botsOn(device).bots?.[id])
      if (last && last.stamp >= stamp && !(strange && !last.strange)) continue
      const wait = last ? last.at + READ_AGAIN - Date.now() : 0
      if (wait > 0) {
        timer ??= setTimeout(() => setTick((n) => n + 1), wait)
        continue
      }
      read.current.set(key, { at: Date.now(), stamp, strange })
      const api = apiFor(device)
      if (!api?.ready) continue
      createBotsClient({ api }).list().then(({ source, workspace }) => {
        if (source === 'daemon') rememberBots(device, workspace)
      }).catch(() => {})
    }
    return () => clearTimeout(timer)
  }, [machines, ready, apiFor, tick])
  return known
}

/// The bots waiting for the person, as machine and bot ids: one with a chat (or
/// a worker of one) that asks, or with an open question of its own.
export function botsWaiting({ sessions = [], chats = {}, byId, archived = new Set(), names = {} }) {
  const waiting = new Set()
  for (const session of sessions) {
    if (archived.has(session.id) || !attentionForSession(session, chats[session.id])) continue
    const bot = ownerBot(session, byId)
    if (bot) waiting.add(`${machineOf(session)}/${bot}`)
  }
  for (const [machine, { bots = {} }] of Object.entries(names)) {
    for (const [id, bot] of Object.entries(bots)) if (bot.asks && !bot.deleted) waiting.add(`${machineKey(machine)}/${id}`)
  }
  return waiting
}
