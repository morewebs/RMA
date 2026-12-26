// What a bot runs on: its App, that App's account, a model with its source,
// and an effort. Each belongs to the one before it, so a new pick clears what
// it no longer fits. The same rules hold where a bot is made, in its panel and
// in its conversation.

import { accountSupport } from './app-accounts.js'
import { SIGNIN_HARNESSES, pickable } from './harness-manager.js'
import { BOT_PERMISSIONS, carryPermission, permissionAfter, startingPermission } from './last-permission.js'
import { findModel } from './model-display.js'
import { APP_SOURCE, connectionOf } from './models/model-sections.js'

/// The run a new bot starts with: the person's own defaults, or the first App
/// that is there. With no App at all it names the default one, which then says
/// that it is not installed.
export function openingRun(apps, defaults = {}) {
  const ready = apps.filter(pickable)
  const app = ready.find((each) => each.id === defaults.harness) ?? ready[0]
    ?? apps.find((each) => each.id === defaults.harness) ?? apps[0] ?? null
  const own = app?.id === defaults.harness
  return {
    harness_id: app?.id ?? null,
    app_account_id: null,
    model: own ? defaults.model ?? null : null,
    default_model_connection_id: null,
    effort: defaults.efforts?.[app?.id] ?? null,
    permission_mode: startingPermission(BOT_PERMISSIONS) ?? BOT_PERMISSIONS.default_permission,
  }
}

const carried = (from, word, to) => carryPermission(permissionAfter(null, { app: from.id, word, modes: from.permission_modes }), to)

/// A permission picked in a conversation, as its bot keeps it. A bot has no
/// Auto, so that one becomes the mode below it that asks.
export const botPermission = (app, word) => carried(app, word, BOT_PERMISSIONS)

/// What a bot's permission is called in the App a conversation starts on. Null
/// for an App without modes, where the computer decides from the bot.
export const chatPermission = (mode, app) => carried(BOT_PERMISSIONS, mode, app)

export const pickApp = (id, account = null) => ({
  harness_id: id, app_account_id: account, model: null, default_model_connection_id: null, effort: null,
})

export const pickAccount = (id) => ({ app_account_id: id ?? null, model: null, default_model_connection_id: null, effort: null })

/// A model and where it comes from move together. A connected model runs on no
/// account, and an effort stays only when the new model has it too.
export function pickModel({ model, source = null }, { effort = null, models = [] } = {}) {
  const connected = connectionOf(source)
  return {
    model: model || null,
    default_model_connection_id: model || connected ? source ?? null : null,
    effort: !connected && effortsOf(models, model).includes(effort) ? effort : null,
    ...(connected ? { app_account_id: null } : {}),
  }
}

export function effortsOf(models, model, fallback = null) {
  const row = findModel(models, model ?? fallback)
  return row?.reasoning_efforts ?? []
}

/// What a chat runs on, as its bot keeps it. A running App reports the model it
/// resolved; the bot keeps the word it is picked by.
export function chatRun({ app, account = null, model = null, source = null, effort = null }, models = []) {
  const connected = connectionOf(source)
  const word = connected ? model : findModel(models, model)?.model ?? model
  return {
    harness_id: app,
    app_account_id: connected ? null : account ?? null,
    model: word || null,
    // A model of the App's own says so, or a default source would take it over.
    default_model_connection_id: source || (word ? APP_SOURCE : null),
    effort: !connected && effortsOf(models, word).includes(effort) ? effort : null,
  }
}

const RUN_FIELDS = ['harness_id', 'app_account_id', 'model', 'default_model_connection_id', 'effort', 'permission_mode']

export const changesRun = (config, patch) => RUN_FIELDS.some((key) => key in patch && (config[key] ?? null) !== (patch[key] ?? null))

/// Why an App cannot run a bot right now, with what puts it right: `install`,
/// `sign-in` (the App's own), or `apps` (the Apps window). Null when it can.
export function appTrouble(app, { name, where = 'this computer', accountId = null, source = null } = {}) {
  if (!app) return { fix: 'apps', text: 'Install an App first. A bot runs on one of your Apps.', blocks: true }
  if (!app.available) return { fix: 'install', text: `${name} is not installed on ${where}.`, blocks: true }
  if (app.enabled === false) return { fix: 'apps', text: `${name} is turned off on ${where}.`, blocks: true }
  if (app.signed_in !== false || app.using_api_key || accountId || connectionOf(source)) return null
  const support = accountSupport(app)
  const viaAccounts = support.supported && support.signIn === 'codex'
  return {
    fix: SIGNIN_HARNESSES.has(app.id) && !viaAccounts ? 'sign-in' : 'apps',
    text: `${name} is not signed in on ${where}.`,
    blocks: false,
  }
}

export const FIX_WORDS = { install: 'Install', 'sign-in': 'Sign in', apps: 'Open Apps' }

/// The Apps to choose from: the ones that are there first, the others after
/// them with what they lack.
export function appChoices(apps) {
  const rank = (app) => (pickable(app) ? 0 : app.available ? 1 : 2)
  return apps
    .map((app, at) => ({ app, at }))
    .sort((a, b) => rank(a.app) - rank(b.app) || a.at - b.at)
    .map(({ app }) => ({ app, note: rank(app) === 0 ? null : rank(app) === 1 ? 'Turned off' : 'Not installed' }))
}
