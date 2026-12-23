// Plugin updates: which catalogs are worth checking, how many updates are
// on offer, and what to say about one that cannot be installed. Nothing
// here installs anything. Pure: tested without a DOM.

import { isStale } from './plugins.js'

// How often an open console looks for a catalog that has gone stale, and how
// long it leaves one that did not come back fresh before asking again.
export const CHECK_EVERY_MS = 60 * 60 * 1000
export const RETRY_MS = 60 * 60 * 1000

/** Stale, enabled marketplaces that at least one installed plugin came from. */
export function marketplacesToCheck({ marketplaces, installed, now = Date.now(), lastTried = () => undefined }) {
  const used = new Set((installed ?? []).map((plugin) => plugin?.marketplace))
  return (marketplaces ?? [])
    .filter((m) => used.has(m.name) && isStale(m, now))
    .filter((m) => {
      const tried = lastTried(m.name)
      return tried === undefined || now - tried >= RETRY_MS
    })
    .map((m) => m.name)
}

export function updateOffered(entry) {
  return Boolean(entry?.installed && entry.update && entry.installable)
}

export function availableUpdates(catalog) {
  return (catalog?.entries ?? []).filter(updateOffered).length
}

export function updateBadgeLabel(count) {
  return `${count} plugin update${count === 1 ? '' : 's'} available`
}

// The daemon opens its reason this way when a plugin requires a feature this
// version does not have.
export function needsNewerApp(entry) {
  return /^it needs a newer RMA\b/.test(entry?.why_not ?? '')
}

/** Why an installed plugin's newer copy is not offered; null when it is, or there is none. */
export function blockedUpdateNote(entry) {
  if (!entry?.installed || !entry.update || entry.installable) return null
  const why = entry.why_not ?? 'this version of RMA cannot install it'
  const lead = needsNewerApp(entry)
    ? `An update is available, but ${why}.`
    : `An update is listed, but it cannot be installed: ${why}.`
  return `${lead} The installed copy keeps working.`
}

/** The daemon's reason an entry cannot be installed, as a sentence. */
export function unavailableNote(entry) {
  const why = entry?.why_not
  if (!why) return null
  return `${why.charAt(0).toUpperCase()}${why.slice(1)}.`
}
