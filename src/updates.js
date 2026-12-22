// Updates, as the console knows them: whether to look at all, what the last
// look found, and the offer waiting to be shown. The rules are in
// update-schedule.js. The shell does the looking and the installing through
// Tauri's updater, which verifies every download against the public key the app
// was built with; nothing here runs on a phone or in a browser tab.
//
// The look is the updater plugin's own request for the release's latest.json,
// and nothing else: the console adds no id, no count and no header of its own.

import { hasTauri, isMobile } from './platform.js'
import { FIRST_TICK, TICK, createUpdatePrefs, shouldAnnounce, tickAction } from './update-schedule.js'

const storage = (() => {
  try {
    return typeof localStorage === 'undefined' ? null : localStorage
  } catch {
    return null
  }
})()
const prefs = createUpdatePrefs(storage)

let state = {
  checking: false, enabled: true, available: null, error: null, failed: null, checkedAt: null, installing: false,
  consent: prefs.read().consent, later: prefs.read().later ?? null, offer: null, offerId: 0,
}
const listeners = new Set()

function set(change) {
  state = { ...state, ...change }
  for (const fn of listeners) fn()
}

export function updateState() {
  return state
}

export function subscribeUpdates(fn) {
  listeners.add(fn)
  return () => listeners.delete(fn)
}

// About must distinguish a successful check from a build with no signing
// key, a failed request, and a result that has not arrived yet.
export function aboutUpdateStatus(state) {
  if (state.installing) return 'installing'
  if (state.checking) return 'checking'
  if (state.error) return 'error'
  if (state.enabled === false) return 'unavailable'
  if (state.available) return 'available'
  return state.checkedAt ? 'current' : 'checking'
}

const raise = (offer) => set({ offer, offerId: state.offerId + 1 })

export const updateConsent = () => prefs.read().consent

/** The person's answer, from the card or the switch. Yes looks at once. */
export function answerUpdates(allowed, { store = prefs, check = checkForUpdates } = {}) {
  store.write({ consent: Boolean(allowed) })
  set({ consent: Boolean(allowed), ...(state.offer === 'ask' || !allowed ? { offer: null } : null) })
  if (allowed) return check()
}

/** The card was on screen: ask again, or announce this version again, a day on. */
export function markOfferShown(offer, { store = prefs, now = Date.now } = {}) {
  if (offer === 'ask') store.write({ askedAt: now() })
  if (offer === 'announce' && state.available) store.write({ snoozedVersion: state.available.version, snoozedAt: now() })
}

/** Later: quiet about this version for a day. The badge and Settings still offer it. */
export function postponeUpdate({ store = prefs, now = Date.now } = {}) {
  if (state.available) {
    // Kept apart from the snooze, which a card merely being shown also sets:
    // only a pressed Later quietens the companion's tint.
    const later = { version: state.available.version, at: now() }
    store.write({ snoozedVersion: later.version, snoozedAt: later.at, later })
    set({ later })
  }
  set({ error: null, offer: null })
}

export function dismissOffer() {
  set({ offer: null, error: null })
}

async function shell(command) {
  const { invoke } = await import('@tauri-apps/api/core')
  return invoke(command)
}

/// Ask the shell whether a newer signed release exists. The shell answers
/// `{ enabled, available }`: a build without the signing key's public half
/// is not switched on and asks nothing of the network. `manual` is a press of
/// Check now, which works whatever the switch says.
export async function checkForUpdates(options) {
  const manual = options?.manual !== false
  if (!hasTauri || isMobile || state.checking || state.installing) return
  const store = options?.store ?? prefs
  set({ checking: true, error: null, failed: null })
  store.write({ lastCheck: Date.now() })
  try {
    const found = await shell('update_check')
    const available = found?.available ?? null
    set({ enabled: found?.enabled !== false, available, checkedAt: Date.now() })
    if (!available) set({ offer: state.offer === 'ask' ? 'ask' : null })
    else if (manual) raise('show')
    else announce(store, Date.now())
  } catch (e) {
    set({ error: e })
  } finally {
    set({ checking: false })
  }
}

function announce(store, now) {
  const version = state.available?.version
  if (shouldAnnounce(store.read(), version, now) && state.offer !== 'announce') raise('announce')
}

/// Which shell command the offer uses. Only a build that can install itself
/// installs (the shell says so with `can_install`); everything else gets the
/// release page. A reply without the flag is treated as link-only, so the
/// console never asks for an install the shell did not offer.
export function installCommand(available) {
  return available?.can_install === true ? 'update_install' : 'update_open_page'
}

/// On a self-updating build, the shell verifies the download, stops the
/// daemon and installs it before restarting into the new version. Elsewhere the
/// shell opens the release page it read at the last check. The console does
/// not pass a URL either way: the shell opens only what it already holds, so
/// this code cannot send the browser anywhere else.
///
/// Resolves to `{ ok, error }`, so the confirmation can say what failed. The
/// state keeps the error as well.
export async function installUpdate() {
  const command = installCommand(state.available)
  if (command === 'update_open_page') {
    try {
      await shell(command)
      return { ok: true, error: null }
    } catch (error) {
      set({ error })
      return { ok: false, error }
    }
  }
  set({ installing: true, error: null, failed: null })
  try {
    await shell(command)
    return { ok: true, error: null }
  } catch (error) {
    set({ installing: false, error, failed: 'install' })
    return { ok: false, error }
  }
}

/// What the top bar shows for an update. It shows only when the shell found a
/// newer release and updates are switched on here. It stays hidden while the
/// install runs, because the app is about to restart. It is red while chats
/// are running, since a restart stops them, and blue otherwise. Blue is the
/// console's cool accent: the palette has no separate blue.
export function updateBadge({ available = null, enabled = false, installing = false, runningChats = 0 } = {}) {
  const running = Math.max(0, Math.floor(Number(runningChats) || 0))
  return {
    show: available != null && Boolean(enabled) && !installing,
    tone: running > 0 ? 'red' : 'blue',
    label: 'Update Available',
    runningChats: running,
  }
}

/// The words of the confirmation. A built-in install restarts the app, so
/// running chats stop. Nothing restarts when the release page opens; the
/// warning there says the chats stop when the user restarts after installing,
/// which is the only restart that can stop them.
export function confirmCopy({ available = null, runningChats = 0, canInstall = false } = {}) {
  const version = available?.version ?? ''
  const count = Math.max(0, Math.floor(Number(runningChats) || 0))
  const danger = count > 0
  const chats = count === 1 ? '1 running chat' : `${count} running chats`
  if (canInstall === true) {
    return {
      title: `RMA ${version} is ready`,
      body: ['The app restarts to install it.'],
      warning: danger ? `${chats} will stop when the app restarts.` : null,
      primary: 'Install and restart',
      danger,
      secondary: 'Not now',
    }
  }
  return {
    title: `RMA ${version} is on the release page`,
    body: ['This build cannot install updates itself. Open the release page to download the new version.'],
    warning: danger ? `${chats} will stop when you restart RMA after installing.` : null,
    primary: 'Open release page',
    danger,
    secondary: 'Not now',
  }
}

/// The schedule: a tick thirty seconds after launch, then one an hour. Every
/// argument is there for the tests: the console calls it bare. Returns a stop
/// function.
export function startUpdateChecks({
  enabled = hasTauri && !isMobile,
  timers = globalThis,
  store = prefs,
  now = Date.now,
  check = () => checkForUpdates({ manual: false }),
  offer = raise,
} = {}) {
  if (!enabled) return () => {}
  store.migrate()
  set({ consent: store.read().consent, later: store.read().later ?? null })
  const tick = (launch) => {
    const action = tickAction(store.read(), { launch, now: now() })
    if (action === 'ask') offer('ask')
    else if (action === 'announce') announce(store, now())
    else if (action === 'check') {
      try {
        check()?.catch?.(() => {})
      } catch {
        /* the look reports its own failure in the state */
      }
    }
  }
  let every
  const first = timers.setTimeout(() => {
    tick(true)
    every = timers.setInterval(() => tick(false), TICK)
  }, FIRST_TICK)
  return () => {
    timers.clearTimeout(first)
    if (every !== undefined) timers.clearInterval(every)
  }
}
