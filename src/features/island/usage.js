// App usage at a glance: what one App has left, and how often to ask. Pure.

import { t } from '../../i18n/index.js'
import { isCorner } from './corner.js'
import { dominantUsed, usageBand } from './folded.js'

/** The App's own sign-in; a named account is not what the island speaks for. */
export function appUsage(accounts, app, now = Date.now()) {
  const row = (accounts ?? []).find((a) => a.app === app && !a.id)
  const used = row ? dominantUsed(row.windows, now) : null
  return { app, left: used == null ? null : 100 - used, band: usageBand(used) }
}

export const usageWords = (left) => (left == null ? t('Not known') : t('{left}% left', { left }))

/** Seconds between reads, or 0 while nothing on screen needs them. */
export function usageCadence({ foldedStyle, usageCompact, usageOpen, position }, state, card = false) {
  // A corner island rests as a tile: it has no folded line and no gauge.
  if (state !== 'open' && isCorner(position)) return 0
  if (state === 'folded') return foldedStyle === 'usage' ? 300 : 0
  if (state === 'compact') return usageCompact ? 60 : 0
  if (card) return 30
  return usageOpen?.length ? 60 : 0
}
