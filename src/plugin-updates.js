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

// Only the updates that need the user: the daemon marks the ones it takes by
// itself `quiet`, and those get no button and no count.
export function updateOffered(entry) {
  return Boolean(entry?.installed && entry.update && entry.installable && !entry.quiet)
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

// The daemon's reasons name a plugin's feature words, which mean nothing to
// the person reading them.
function plainReason(why) {
  const version = /^it needs a newer RMA: version (\S+) or later\b/.exec(why)?.[1]
  if (version) return `it needs RMA ${version} or later`
  if (/^it needs a newer RMA\b/.test(why)) return 'it needs a newer version of RMA'
  if (/^its '(requires|min_version)'/.test(why)) return 'its listing has a mistake'
  return why
}

/** A failed read or install, as the dialog says it. */
export function plainInstallError(message) {
  return /\bit needs a newer RMA\b/i.test(message)
    ? 'This plugin needs a newer version of RMA. Update RMA, then try again.'
    : message.replace(/^The daemon refused this: /, 'RMA could not do this: ')
}

/** Why an installed plugin's newer copy is not offered; null when it is, or there is none. */
export function blockedUpdateNote(entry) {
  if (!entry?.installed || !entry.update || entry.installable) return null
  const why = plainReason(entry.why_not ?? 'this version of RMA cannot install it')
  const lead = needsNewerApp(entry)
    ? `An update is available, but ${why}.`
    : `An update is listed, but it cannot be installed: ${why}.`
  return `${lead} The installed copy keeps working.`
}

/** The daemon's reason an entry cannot be installed, as a sentence. */
export function unavailableNote(entry) {
  if (!entry?.why_not) return null
  const why = plainReason(entry.why_not)
  return `${why.charAt(0).toUpperCase()}${why.slice(1)}.`
}

// Catalogs of the account's computers, as this console last read them. A
// phone's Plugins page shows a computer the console is not connected to, and
// the badges leading to that page count from here.
const catalogs = new Map()
const listeners = new Set()
let badgeMachine = null

function changed() {
  for (const listener of listeners) listener()
}

export function subscribeCatalogs(listener) {
  listeners.add(listener)
  return () => listeners.delete(listener)
}

export function rememberCatalog(machine, catalog) {
  if (catalogs.get(machine) === catalog) return
  catalogs.set(machine, catalog)
  changed()
}

export function knownCatalog(machine) {
  return catalogs.get(machine)
}

/** Whose updates the badges count: null for the console's own, '' for none. */
export function setBadgeMachine(machine) {
  if (badgeMachine === machine) return
  badgeMachine = machine
  changed()
}

export function badgeCatalog(consoleValue) {
  if (consoleValue?.scopedMachine || badgeMachine === null) return consoleValue?.catalog
  return knownCatalog(badgeMachine)
}

/** One quiet round for a computer: read its catalog, and refresh what is stale. */
export async function checkMachineUpdates({ api, machine, tried }) {
  const read = async () => {
    const before = knownCatalog(machine)
    const catalog = await api.marketplaceCatalog()
    // The page may have read a newer one while this was on its way.
    if (catalog && knownCatalog(machine) === before) rememberCatalog(machine, catalog)
  }
  const [plugins, marketplaces] = await Promise.all([api.plugins(), api.marketplaces(), read()])
  const key = (name) => `${machine}|${name}`
  const names = marketplacesToCheck({
    marketplaces,
    installed: plugins?.installed,
    lastTried: (name) => tried.get(key(name)),
  })
  if (!names.length) return
  for (const name of names) tried.set(key(name), Date.now())
  await Promise.allSettled(names.map((name) => api.refreshMarketplace(name)))
  await read()
}
