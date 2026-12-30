// How much RMA itself has added to a chat's context: its tool list, what it
// puts around messages, and what its tools answered. The daemon keeps the
// sizes in characters (`GET /sessions/{id}/added-context`); four characters
// are about one token, the unit the context figure is in.

import { useEffect, useState } from 'react'
import { seg } from './shape.js'

const PART_NAMES = {
  bot_brief: 'bot brief',
  bot_answers: 'your answers',
  carried_history: 'earlier messages',
  origin_line: 'sender lines',
  browser_tabs: 'open tabs',
  server_setup: 'server setup',
  plugin_opening: 'plugins',
  plugin_context: 'plugins',
}

const count = (n) => (Number.isFinite(n) && n > 0 ? n : 0)

// What is in the App's conversation now, as [name, tokens] rows, largest
// first. Null when the daemon does not say (an older one, or none reached).
export function addedRows(sizes) {
  const now = sizes?.conversation
  if (!now || !Array.isArray(now.parts)) return null
  const chars = new Map([
    ['tool list', count(sizes.tool_list)],
    ['tool results', count(now.tool_results)],
  ])
  for (const row of now.parts) {
    const name = PART_NAMES[row?.part] ?? 'other'
    chars.set(name, (chars.get(name) ?? 0) + count(row?.chars))
  }
  return [...chars]
    .filter(([, n]) => n > 0)
    .map(([name, n]) => [name, Math.ceil(n / 4)])
    .sort((a, b) => b[1] - a[1])
}

export function addedTokens(rows) {
  return rows ? rows.reduce((sum, [, tokens]) => sum + tokens, 0) : null
}

// The sizes for one chat, read again as each turn opens and closes.
export function useAddedContext(api, chatId, turnOpen) {
  const [read, setRead] = useState(null)
  useEffect(() => {
    if (!chatId || !api?.ready || typeof api.call !== 'function') return undefined
    let cancelled = false
    api
      .call('GET', `/sessions/${seg(chatId)}/added-context`)
      .then((sizes) => {
        if (!cancelled) setRead({ chatId, rows: addedRows(sizes) })
      })
      // An older daemon has no such route: the row is left out.
      .catch(() => {})
    return () => {
      cancelled = true
    }
  }, [api, chatId, turnOpen])
  return read?.chatId === chatId ? read.rows : null
}
