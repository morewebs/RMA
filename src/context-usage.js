// What fills a chat's context, in its App's own numbers
// (`GET /sessions/{id}/context`). Only some Apps report it, and only while
// they run; without it the console shows what it can estimate.

import { useCallback, useEffect, useState } from 'react'
import { seg } from './shape.js'

// The sizes Claude Code itself offers. `null` lets the App choose.
export const AUTO_COMPACT_SIZES = [null, 300_000, 400_000, 500_000, 1_000_000]

const size = (n) => (Number.isFinite(n) && n > 0 ? n : 0)

const rowsOf = (parts, kind) => parts
  .filter((part) => part?.kind === kind && size(part.tokens) > 0)
  .map((part) => ({
    id: String(part.id),
    name: String(part.name).replace(/ \(deferred\)$/i, ''),
    tokens: part.tokens,
    items: Array.isArray(part.items) ? part.items : [],
  }))
  .sort((a, b) => b.tokens - a.tokens)

const sum = (rows) => rows.reduce((total, row) => total + row.tokens, 0)

// The answer as the card draws it, or null when there is none.
export function readContextUsage(answer) {
  if (!Array.isArray(answer?.parts) || !(answer.window > 0) || !Number.isFinite(answer.used)) return null
  const auto = answer.auto_compact
  const reserved = sum(rowsOf(answer.parts, 'buffer'))
  return {
    used: answer.used,
    window: answer.window,
    parts: rowsOf(answer.parts, 'used'),
    deferred: rowsOf(answer.parts, 'deferred'),
    reserved,
    left: Math.max(0, answer.window - answer.used - reserved),
    autoCompact: auto ? { enabled: auto.enabled === true, chosen: auto.chosen ?? null, canChange: auto.can_change === true } : null,
  }
}

// One chat's reading, asked again as each turn opens and closes and when
// `again` changes. `setAutoCompact` resolves once the App has taken it.
export function useContextUsage(api, chatId, turnOpen, again) {
  const [read, setRead] = useState(null)
  const usable = Boolean(chatId && api?.ready && typeof api.call === 'function')
  useEffect(() => {
    if (!usable) return undefined
    let cancelled = false
    api.call('GET', `/sessions/${seg(chatId)}/context`)
      .then((answer) => { if (!cancelled) setRead({ chatId, usage: readContextUsage(answer) }) })
      // An older daemon has no such route.
      .catch(() => { if (!cancelled) setRead(null) })
    return () => { cancelled = true }
  }, [api, usable, chatId, turnOpen, again])
  const setAutoCompact = useCallback(async (tokens) => {
    const answer = await api.call('POST', `/sessions/${seg(chatId)}/context`, { auto_compact: tokens })
    const usage = readContextUsage(answer)
    if (usage) setRead({ chatId, usage })
  }, [api, chatId])
  return { usage: read?.chatId === chatId ? read.usage : null, setAutoCompact }
}
