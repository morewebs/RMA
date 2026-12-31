// The permission the person chose last, in any permission control. The next new
// chat, bot and automation start with it, and it can be changed there again.
// Only a person's own pick is remembered: call rememberPermission from the
// control, never for a value a bot, a worker, a rule, a plugin or sync has set.

import { canonicalPermissionId, hasPlanToggle, permissionModeItems, resolvePermissionWord } from './permission-modes.js'

const KEY = 'openremote-last-permission'
// Where an earlier RMA kept a default permission for each App.
const OLD_KEY = 'openremote-defaults'

// From what allows the least to what allows the most.
const ALLOWS = ['plan', 'manual', 'accept_edits', 'auto', 'bypass_permissions']
// These ask nothing and still refuse, which is less than Bypass allows
// (permission-modes.js), so they stand for no mode of another App.
const OWN_WORDS = /^(never|dont[-_]?ask)$/i

/** A bot's own words for the shared modes, in the shape of an App's row. */
export const BOT_PERMISSIONS = Object.freeze({
  id: 'bot',
  default_permission: 'ask_for_approval',
  permission_modes: Object.freeze([
    { w: 'read_only', means: 'plan' },
    { w: 'ask_for_approval', means: 'manual' },
    { w: 'workspace_write', means: 'accept_edits' },
    { w: 'full_access', means: 'bypass_permissions' },
  ].map(Object.freeze)),
})

const text = (value) => (typeof value === 'string' && value.trim() ? value.trim() : null)

// What an App offers, each with the shared mode it stands for.
function offers(modes) {
  const rows = modes ?? []
  if (rows.some((row) => row?.means)) return rows.map(({ w, means }) => ({ word: w, words: [w], means }))
  return permissionModeItems(rows).map((item) => ({
    word: item.id,
    words: item.wireWords,
    means: item.canonical ?? canonicalPermissionId(item.id, rows.find((row) => row?.w === item.id), rows),
  }))
}

function readMemory(raw) {
  const chosen = text(raw?.chosen?.app) && text(raw.chosen.word)
    ? { app: raw.chosen.app, word: raw.chosen.word, means: ALLOWS.includes(raw.chosen.means) ? raw.chosen.means : null } : null
  const byApp = Object.fromEntries(Object.entries(raw?.byApp ?? {}).filter(([, word]) => text(word)))
  return { chosen, byApp }
}

/** What is remembered once the person picked `word` for an App that offers `modes`. */
export function permissionAfter(memory, { app, word, modes }) {
  const combined = hasPlanToggle(modes) && word?.startsWith?.('plan+') && resolvePermissionWord(modes, word) === word
  const pick = combined ? { word, means: 'plan' } : offers(modes).find(({ words }) => words.includes(word))
  if (!text(app) || !pick) return readMemory(memory)
  return readMemory({
    chosen: { app, word: pick.word, means: OWN_WORDS.test(pick.word) ? null : pick.means },
    byApp: { ...memory?.byApp, [app]: pick.word },
  })
}

/**
 * The word something new starts with on this App (`{ id, permission_modes,
 * default_permission }`), or null for the App's own default. Another App's mode
 * with the same meaning comes first, then the last one picked for that App,
 * then its default. None of them may allow more than what was chosen: where all
 * would, the closest one below is taken, or the strictest the App has. With
 * nothing chosen yet, an App has only what was set for it alone.
 */
export function carryPermission(memory, app) {
  const { chosen, byApp } = readMemory(memory)
  const modes = offers(app?.permission_modes)
  if (!modes.length) return null
  const named = (word) => modes.find(({ words }) => words.includes(word))
  if (!chosen) return named(byApp[app.id])?.word ?? null
  if (chosen.app === app.id && named(chosen.word)) return named(chosen.word).word
  if (chosen.means === 'plan' && chosen.word.startsWith('plan+') && hasPlanToggle(app.permission_modes)) {
    return resolvePermissionWord(app.permission_modes, chosen.word)
  }
  const same = chosen.means && modes.find(({ means }) => means === chosen.means)
  if (same) return same.word

  const rank = ({ means }) => ALLOWS.indexOf(means)
  // A mode with no shared meaning is taken to ask.
  const limit = ALLOWS.indexOf(chosen.means ?? 'manual')
  const fits = (mode) => mode && rank(mode) >= 0 && rank(mode) <= limit
  const own = [named(byApp[app.id]), named(app.default_permission)].find(fits)
  if (own) return own.word
  const known = modes.filter((mode) => rank(mode) >= 0).sort((a, b) => rank(a) - rank(b))
  return (known.filter(fits).at(-1) ?? known[0])?.word ?? null
}

/** An earlier RMA's default permissions. Each was set for its own App, so none is the one for all. */
export const migratePermission = (defaults) => readMemory({ byApp: defaults?.permissions })

/**
 * What is stored, read. A short-lived build took an old default for the choice
 * for every App, and could store that. A choice not marked as `picked` that is
 * one of those defaults and allows more than asking is not trusted.
 */
export function readStored(raw, defaults) {
  if (!raw) return migratePermission(defaults)
  const memory = readMemory(raw)
  const { chosen } = memory
  const old = chosen && migratePermission(defaults).byApp[chosen.app] === chosen.word
  const asks = ALLOWS.indexOf(chosen?.means ?? 'manual') <= ALLOWS.indexOf('manual')
  return raw.picked || !old || asks ? memory : { ...memory, chosen: null }
}

const stored = (key) => {
  try { return JSON.parse(localStorage.getItem(key)) } catch { return null }
}

export const loadPermission = () => readStored(stored(KEY), stored(OLD_KEY))

/** The person picked this permission. See the rule at the top for who may call it. */
export function rememberPermission(app, word, modes) {
  if (!text(app) || !offers(modes).some(({ words }) => words.includes(word))) return
  try {
    localStorage.setItem(KEY, JSON.stringify({ ...permissionAfter(loadPermission(), { app, word, modes }), picked: true }))
  } catch { /* storage unavailable */ }
}

/** What something new starts with on this App: see carryPermission. */
export const startingPermission = (app) => carryPermission(loadPermission(), app)

/** The word shown for `from`, as `to` has it, when the person goes to another App. Remembers nothing. */
export function movedPermission(word, from, to, memory = loadPermission()) {
  // Before anything is chosen, what an App starts with is its own alone.
  const unasked = !memory?.chosen && [memory?.byApp?.[from?.id], from?.default_permission].includes(word)
  return carryPermission(word && !unasked ? permissionAfter(memory, { app: from?.id, word, modes: from?.permission_modes }) : memory, to)
}
