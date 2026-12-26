// App usage at a glance: what one App has left, and how often to ask. Pure.

import { periodLimits } from '../../app-usage.js'
import { harnessName } from '../../harness-names.js'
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
export function usageCadence(prefs, state, card = false) {
  const shown = shownCadence(prefs, state, card)
  // The tray is there whatever the island does, and five minutes is enough for it.
  return prefs.usageTray ? Math.min(shown || TRAY_EVERY, TRAY_EVERY) : shown
}

const TRAY_EVERY = 300

/** "Claude Code: 5 hours 62% left, Week 80% left", one line for each App. */
export function trayLines(view) {
  return view.accounts.filter((account) => !account.id && account.windows?.length).map((account) => {
    // Its menu has one short line for an App, so of several model groups the tightest speaks.
    const { fiveHour, weekly } = periodLimits(account)
    const other = account.windows.filter((w) => w.period !== '5h' && w.period !== 'weekly')
    const limits = [fiveHour, weekly, ...other].filter(Boolean)
      .map((w) => t('{limit} {left}% left', { limit: w.name, left: w.left }))
    return limits.length ? `${harnessName(account.app)}: ${limits.join(', ')}` : null
  }).filter(Boolean)
}

function shownCadence({ foldedStyle, usageCompact, usageOpen, position }, state, card) {
  // A corner island rests as a tile: it has no folded line and no gauge.
  if (state !== 'open' && isCorner(position)) return 0
  if (state === 'folded') return foldedStyle === 'usage' ? 300 : 0
  if (state === 'compact') return usageCompact ? 60 : 0
  if (card) return 30
  return usageOpen?.length ? 60 : 0
}
