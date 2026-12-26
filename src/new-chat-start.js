// What a new chat starts with: what the person used last, or one combination
// that is always the same. One stored value on this device, which Settings and
// the star on a saved setup both show and change.

import { harnessLabel } from './harness-names.js'
import { prettyModelName } from './model-display.js'
import { carryPermission } from './last-permission.js'
import { carriedPermissionWord } from './permission-modes.js'
import { loadStoredPresets } from './settings.js'

const KEY = 'openremote-new-chat-start'
// Read once, to move what an earlier RMA kept there.
const OLD_KEY = 'openremote-defaults'

const word = (value) => (typeof value === 'string' && value.trim() ? value.trim() : null)

/** An App with its model, effort and permission, repaired. Null when it names no App. */
function combination(raw) {
  const harness = word(raw?.harness)
  return harness ? {
    harness, model: word(raw.model), effort: word(raw.effort), permission: word(raw.permission),
    // The person's own model server, where the model comes from one.
    ...(word(raw.source) ? { source: word(raw.source) } : {}),
  } : null
}

function readStart(raw) {
  const setupId = word(raw?.setupId)
  const fixed = combination(raw?.fixed)
  const same = raw?.mode === 'same' && Boolean(setupId || fixed)
  return {
    mode: same ? 'same' : 'last',
    // A setup is starred only while new chats start with it.
    setupId: same ? setupId : null,
    fixed,
    // Its permission is the one chosen last anywhere (last-permission.js).
    last: combination({ ...raw?.last, permission: null }),
    told: word(raw?.told),
  }
}

/**
 * The value for someone who had an earlier RMA: a starred setup, or defaults
 * they really changed, stay in charge. A model without an App is no change:
 * the old Settings page wrote one by being looked at. A permission alone is
 * remembered by itself (last-permission.js).
 */
export function migrateStart({ defaults = null, setups = [] } = {}) {
  const words = (map) => (map && typeof map === 'object' && !Array.isArray(map) ? map : {})
  const efforts = words(defaults?.efforts)
  const permissions = words(defaults?.permissions)
  const app = word(defaults?.harness)
  const harness = app ?? Object.keys(efforts).find((id) => word(efforts[id]))
  const changed = combination({
    harness, model: app ? defaults.model : null, effort: efforts[harness], permission: permissions[harness],
  })
  const star = setups.find((setup) => setup?.default === true && word(setup.harness)) ?? null
  return readStart({
    mode: star || changed ? 'same' : 'last',
    setupId: star?.id,
    fixed: star && !word(star.id) ? star : changed,
  })
}

const stored = (key) => {
  try { return JSON.parse(localStorage.getItem(key)) } catch { return null }
}
const store = (start) => {
  try { localStorage.setItem(KEY, JSON.stringify(start)) } catch { /* storage unavailable */ }
}

export function loadStart() {
  const raw = stored(KEY)
  if (raw && typeof raw === 'object') return readStart(raw)
  const start = migrateStart({ defaults: stored(OLD_KEY), setups: loadStoredPresets() })
  store(start)
  return start
}

const listeners = new Set()

/** Follow changes as `(start, { reopen })`. `reopen` is a change made in Settings, over an open page. */
export function onStartChanged(fn) {
  listeners.add(fn)
  return () => listeners.delete(fn)
}

function saveStart(partial, { reopen = false } = {}) {
  const start = readStart({ ...loadStart(), ...partial })
  store(start)
  for (const fn of listeners) fn(start, { reopen })
  return start
}

/** New chats start with this saved setup. That is its star. */
export const startWithSetup = (setupId, options) => saveStart({ mode: 'same', setupId, told: null }, options)
/** New chats always start with this App, model, effort and permission. */
export const startWithSame = (fixed, options) => saveStart({ mode: 'same', setupId: null, fixed, told: null }, options)
/** New chats start with what was used last. */
export const startWithLast = (options) => saveStart({ mode: 'last', setupId: null, told: null }, options)
/** The person started a chat with this. */
export const rememberLast = (used) => saveStart({ last: used })

const goneKey = (gone) => [gone.what, gone.harness, gone.model].filter(Boolean).join('/')

/** Whether the person still has to hear that this is gone. True once for each thing. */
export function tellGone(gone) {
  const start = loadStart()
  if (start.told === goneKey(gone)) return false
  // A setup that is gone cannot come back, so nothing is left to wait for.
  saveStart({ told: goneKey(gone), ...(gone.what === 'setup' ? { mode: 'last' } : {}) })
  return true
}

/** Why a new chat does not start with what was chosen for it. */
export function goneWords(gone, { apps = null, where = 'this computer', last = null } = {}) {
  const app = harnessLabel(gone.harness, apps ?? undefined)
  const what = gone.what === 'setup' ? 'The starred setup is gone'
    : gone.what === 'app' ? `${app} is not on ${where}`
      : `${app} no longer has ${prettyModelName(gone.model, gone.harness)}`
  return `${what}, so new chats start with ${last ? 'what you used last' : "the App's own defaults"}.`
}

const EMPTY = Object.freeze({
  harness: null, model: null, source: null, effort: null, permission: null, fast: false, projectId: null, gone: null,
})

/**
 * What a new chat starts with: the one rule for every place that starts one.
 *
 *   start    loadStart()
 *   setups   the saved setups
 *   apps     the App rows of the computer it runs on, null while unknown
 *   models   `{ app, rows }`, one App's model list, once it has answered
 *   sources  the ids of that computer's model servers, null while unknown
 *   gone     what an earlier answer already ruled out
 *   permissions  loadPermission()
 *
 * `gone` in the answer names the chosen setup, App or model that is not there,
 * and the rest is then what was used last, with the permission chosen last.
 */
export function resolveStart({ start, setups = [], apps = null, models = null, sources = null, gone = null, permissions = null }) {
  const always = start.mode === 'same'
  const chosen = !always ? null : start.setupId ? setups.find(({ id }) => id === start.setupId) ?? null : start.fixed
  const rowOf = (app) => apps?.find(({ id }) => id === app) ?? null
  const listed = ({ harness, model, source }) => {
    if (!model) return true
    if (source) return !sources || sources.includes(source)
    return models?.app !== harness || !models.rows?.length || models.rows.some((row) => row.model === model)
  }

  const missing = gone ?? (always && !chosen ? { what: 'setup' }
    : chosen && apps && !rowOf(chosen.harness) ? { what: 'app', harness: chosen.harness }
      : chosen && !listed(chosen) ? { what: 'model', harness: chosen.harness, model: chosen.model } : null)
  // The project of a setup does not depend on its App.
  const projectId = chosen?.projectId ?? null

  if (chosen && !missing) {
    const row = rowOf(chosen.harness)
    return {
      ...EMPTY,
      harness: chosen.harness,
      model: chosen.model ?? null,
      source: chosen.source ?? null,
      effort: chosen.effort ?? null,
      permission: row ? carriedPermissionWord(row.permission_modes, chosen.permission) : chosen.permission ?? null,
      fast: chosen.fast === true && row?.fast_supported !== false,
      projectId,
      ...(chosen.appAccountId ? { appAccountId: chosen.appAccountId } : {}),
    }
  }
  const { last } = start
  const row = last && rowOf(last.harness)
  if (!last || (apps && !row)) return { ...EMPTY, projectId, gone: missing }
  const has = listed(last)
  return {
    ...EMPTY,
    harness: last.harness,
    model: has ? last.model : null,
    source: has ? last.source ?? null : null,
    effort: has ? last.effort : null,
    permission: row ? carryPermission(permissions, row) : null,
    projectId,
    gone: missing,
  }
}
