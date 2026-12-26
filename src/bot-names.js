// What this console knows about the bots of each machine it can reach: enough
// to put a bot's name on its chats wherever they are listed (search, the board,
// notifications, the island), and to know that a bot is gone.
//
// Names come from `GET /bots`. Bots fills this when it is open, and the shell
// asks once when a chat of an unknown bot shows up (use-bot-desk.js). A chat
// whose bot is not known yet keeps its own title.

import { OWN_MACHINE, botOf, conversationKey, groupIdOf, isBackgroundRun, isGroupKey, runTitle, runWord } from './bot-chats.js'
import { countNeedsYou } from './bots.js'
import { chatTitle } from './shape.js'

const KEY = 'openremote-bot-names'
const listeners = new Set()
let own = null
let known = null

const record = (value) => (value && typeof value === 'object' && !Array.isArray(value) ? value : {})

function load() {
  if (known) return known
  try {
    known = record(JSON.parse(globalThis.localStorage?.getItem(KEY) ?? 'null'))
  } catch {
    known = {}
  }
  return known
}

function keep(next) {
  known = next
  try {
    globalThis.localStorage?.setItem(KEY, JSON.stringify(next))
  } catch {
    /* storage unavailable: known for this window */
  }
  for (const listener of listeners) listener()
}

export const subscribeBotNames = (listener) => {
  listeners.add(listener)
  return () => listeners.delete(listener)
}

// The island and pop-out windows read what the main window learned.
globalThis.addEventListener?.('storage', (event) => {
  if (event.key !== KEY) return
  known = null
  for (const listener of listeners) listener()
})

/// The whole record, the same object until something in it changes.
export const botNames = () => load()

export function setOwnDevice(device) {
  own = device ?? null
}

/// The key a machine's bots are kept under: this computer has its own word,
/// because its device id arrives late or never.
export const machineKey = (machine) => (!machine || machine === own ? OWN_MACHINE : machine)
export const machineOf = (session) => machineKey(session?.executor)

/// Remember a machine's bots. One that is no longer listed stays, marked as
/// deleted, so its old chats still say whose they were.
export function rememberBots(machine, { bots = [], groups = [] }) {
  const key = machineKey(machine)
  const before = record(load()[key])
  const next = {}
  for (const [id, bot] of Object.entries(record(before.bots))) next[id] = { ...bot, asks: 0, deleted: true }
  for (const bot of bots) {
    const asks = countNeedsYou(bot)
    next[bot.config.id] = {
      name: bot.config.name, avatar: bot.config.avatar ?? null,
      ...(asks ? { asks } : {}),
      ...(bot.config.deleted_at != null ? { deleted: true } : {}),
    }
  }
  const entry = { bots: next, groups: groups.map(({ id, name, bot_ids }) => ({ id, name, bot_ids })) }
  if (JSON.stringify(entry) === JSON.stringify(before)) return
  keep({ ...load(), [key]: entry })
}

export const botsOn = (machine) => record(load()[machineKey(machine)])

/// Tests start from nothing.
export function forgetBotNames() {
  known = {}
  own = null
}

/// The name to put on a bot's chat, or null when it is not one, or its bot is
/// not known here.
export function botLabel(session) {
  const id = botOf(session)
  if (!id) return null
  const { bots = {}, groups = [] } = botsOn(session.executor)
  const key = conversationKey(session, groups)
  const name = isGroupKey(key) ? groups.find((group) => group.id === groupIdOf(key))?.name : bots[id]?.name
  if (!name) return null
  if (!isBackgroundRun(session)) return bots[id]?.deleted && !isGroupKey(key) ? `${name} (deleted)` : name
  const title = runTitle(session)
  return `${name} · ${title === name ? runWord(session) : title}`
}

/// What every list outside Bots calls a chat: its bot's name when it has one,
/// its own title otherwise. `live` is the open chat, whose title is newer.
export const chatLabel = (session, live = null) => botLabel(session) ?? chatTitle({ title: live?.title ?? session?.title })
