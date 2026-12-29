// The model picker's two sections: the App's own models, and the models the
// person connected on the machine the chat runs on. Pure, so what is listed,
// what is off and why, and what a pick sets are tested without a DOM.

import { prettyModelName } from '../model-display.js'
import { CONNECTABLE_APPS, connectionFailure, isChatGpt, voiceOnly } from './connections.js'

/// The source word for "the App's own provider", as the daemon takes it.
export const APP_SOURCE = 'app'
export const APP_SECTION = 'app'
export const YOUR_SECTION = 'yours'
export const CONNECT_ROW = '\nconnect'

// The Apps RMA can hand a connection to. Anything else gets the second
// section only once a machine says one of its connections works there.
const CONNECTABLE = new Set(['claude', 'codex', 'opencode', 'kilo', 'pi', 'freehand'])

/// A connection id, or null for the App's own. A chat stores nothing for the
/// App's own, and a new chat can also say so in as many words.
export function connectionOf(source) {
  return source && source !== APP_SOURCE ? source : null
}

/// A row carries its connection in its id. Neither part can hold a newline:
/// the daemon refuses control characters in both.
export function connectionRowId(connectionId, model) {
  return `${connectionId}\n${model}`
}

const isChat = (model) => !model.type || model.type === 'chat'
const modelName = (model) => prettyModelName(model.name || model.id)

/// Whether this App can have a "Your models" section on a machine. A machine
/// that has not answered, or whose RMA is too old to, has App models only.
export function takesConnections(app, connections) {
  if (!app || !Array.isArray(connections)) return false
  return CONNECTABLE.has(app)
    || connections.some((entry) => entry.apps?.[app] && entry.apps[app].state !== 'unsupported')
}

/// Why this App cannot use a connection right now, in one sentence, or null
/// when it can. `sharing` is the machine's { on } for using ChatGPT across Apps.
/// Without it a new Codex chat still works, as a chat without tools, but one
/// that exists (`inChat`) cannot move to ChatGPT or go on there.
export function sourceProblem({ app, appName, connection, sharing = null, inChat = false }) {
  if (!connection) return 'This model source was removed.'
  const { name } = connection
  if (connection.enabled === false) return `${name} is turned off.`
  const use = connection.apps?.[app]
  if (isChatGpt(connection) && sharing?.on === false && (app !== 'codex' || inChat)) {
    if (app === 'codex') return 'ChatGPT chats in Codex have no tools right now. Start a new chat to go on without them.'
    return sharing.reason || `ChatGPT isn't available in ${appName} right now.`
  }
  if (!use || use.state === 'unsupported') return use?.reason || `${name} doesn't work in ${appName}.`
  if (use.enabled === false) return `${name} is turned off for ${appName}.`
  if (use.state === 'failed') return use.reason || connectionFailure(connection)?.title || `${name} isn't answering.`
  return null
}

// One model is tested when a source is connected, so nearly every row would
// say it was not. Only what changes the choice is said.
function modelDetail(model) {
  return model.tools === false ? "Can chat but can't edit files" : null
}

function connectionRows({ app, appName, connection, sharing, chosen, inChat, canSignIn }) {
  const problem = sourceProblem({ app, appName, connection, sharing, inChat })
  const subgroup = { id: connection.id, label: connection.name }
  const row = (model, over = {}) => ({
    id: connectionRowId(connection.id, model.id),
    name: modelName(model),
    // The server's own id finds the row too, however its name was tidied.
    searchText: `${model.id} ${connection.name}`,
    detail: modelDetail(model),
    group: YOUR_SECTION,
    subgroup,
    source: connection.id,
    model: model.id,
    ...over,
  })
  const listed = (connection.models ?? []).filter(isChat)
  const kept = chosen === undefined ? null : listed.find((model) => model.id === chosen) ?? { id: chosen ?? '', name: chosen ?? connection.name }
  if (problem) {
    // A source the person turned off, or that never worked here, is only
    // worth a row while something still points at it.
    const use = connection.apps?.[app]
    const stopped = use?.state === 'failed' || (isChatGpt(connection) && sharing?.on === false && use?.state !== 'unsupported')
    const broke = connection.enabled !== false && use?.enabled === true && stopped
    if (!kept && !broke) return []
    // Signed out is the one problem this row can put right itself.
    const signIn = canSignIn && isChatGpt(connection) && use?.state === 'failed'
      && connectionFailure(connection)?.action === 'signin'
    // One row for the whole source: a dead server's hundred models say the
    // same thing a hundred times.
    return [{
      ...row(kept ?? { id: '' }, {
        name: kept ? modelName(kept) : connection.name,
        detail: problem,
        ...(signIn ? { action: true, signIn: true } : { disabled: true }),
      }),
      searchText: [connection.name, ...listed.map((model) => model.id)].join(' '),
      ...(kept ? {} : { subgroup: null }),
    }]
  }
  const rows = listed.map((model) => row(model))
  // A model its server stopped listing stays while the chat still runs on it.
  if (kept?.id && !listed.includes(kept)) rows.unshift(row(kept, { detail: 'No longer listed by this source' }))
  return rows
}

/// The rows and sections of the picker. `appModels` are the App's own rows,
/// already named; `selected` is { model, source }; `collapsed` is
/// { [section]: true }. With `connections` null the App's rows come back alone
/// and `groups` is null, which is the plain list.
///
/// `canConnect` offers "Add models"; without it (another machine, whose
/// connections are set up there) an empty section says `emptyLine`. With
/// `canSignIn` the row of a signed-out ChatGPT can be chosen, to sign in again.
export function modelSections({
  app, appName = app, appModels = [], connections = null, sharing = null, selected = {}, collapsed = {},
  canConnect = true, emptyLine = 'No models connected', inChat = false, canSignIn = false,
}) {
  const source = connectionOf(selected.source)
  const selectedId = source ? connectionRowId(source, selected.model ?? '') : selected.model ?? ''
  if (!takesConnections(app, connections)) {
    return { items: appModels, groups: null, selectedId: selected.model ?? '' }
  }
  const items = appModels.map((row) => ({ ...row, group: APP_SECTION, source: APP_SOURCE, model: row.id }))
  let yours = 0
  const add = (row) => { items.push(row); yours += 1 }
  for (const connection of connections) {
    const chosen = connection.id === source ? selected.model ?? null : undefined
    connectionRows({ app, appName, connection, sharing, chosen, inChat, canSignIn }).forEach(add)
  }
  if (source && !connections.some((entry) => entry.id === source)) {
    // A phone only sees the machine's shareable sources, not its plans.
    const remote = inChat && !canConnect
    add({
      id: selectedId,
      name: selected.model ? prettyModelName(selected.model) : remote ? 'Current model' : 'Removed model',
      detail: remote ? 'Managed on the computer running this chat.' : sourceProblem({ app, appName, connection: null }),
      disabled: true,
      group: YOUR_SECTION,
      source,
      model: selected.model ?? '',
    })
  }
  if (canConnect) items.push({ id: CONNECT_ROW, name: 'Add models', group: YOUR_SECTION, action: true })
  else if (!yours) items.push({ id: '\nnone', name: emptyLine, group: YOUR_SECTION, disabled: true })
  return {
    items,
    selectedId,
    groups: [
      { id: APP_SECTION, label: appName, collapsed: Boolean(collapsed[APP_SECTION]) },
      { id: YOUR_SECTION, label: 'Your models', collapsed: Boolean(collapsed[YOUR_SECTION]) },
    ],
  }
}

/// What picking a row sets: the model and its source, always together.
export function pickedModel(items, id) {
  const row = items.find((item) => item.id === id)
  if (!row || row.disabled || row.action) return null
  return { model: row.model ?? row.id, source: row.source ?? APP_SOURCE }
}

/// A connection's own row for a model, or null where it lists none.
export function connectedModel(connections, source, model) {
  return connections?.find((entry) => entry.id === connectionOf(source))
    ?.models?.find((entry) => entry.id === model) ?? null
}

/// The name a chat shows for a model that comes from a connection.
export function connectedModelName(connections, source, model) {
  if (!model) return null
  const found = connectedModel(connections, source, model)
  return found ? modelName(found) : prettyModelName(model)
}

/// The connection an App starts new chats on, with the model to start with, or
/// null when it uses its own. The machine starts there even when the last test
/// failed, so one that may not work is still the answer: the screen shows it
/// with its reason. `model` is null while none is known.
export function defaultConnection({ app, connections }) {
  const connection = connections?.find((entry) =>
    entry.enabled !== false && entry.apps?.[app]?.enabled !== false && entry.apps?.[app]?.is_default)
  if (!connection) return null
  return { source: connection.id, model: (connection.models ?? []).find(isChat)?.id ?? null }
}

/// The one change the picker offers to where new chats of an App start, or null
/// when they already start on what is picked. `connection` is null for the
/// App's own models, `from` is the default it replaces. A ChatGPT plan is never
/// a default: a chat would spend it unasked.
export function startOffer({ app, appName, source, connections, sharing = null }) {
  if (!connections) return null
  const now = defaultConnection({ app, connections })?.source ?? null
  const picked = connectionOf(source)
  if (picked === now) return null
  if (!picked) return source === null ? null : { connection: null, from: now, name: `${appName}'s own models` }
  const connection = connections.find((entry) => entry.id === picked)
  if (!connection || isChatGpt(connection) || sourceProblem({ app, appName, connection, sharing })) return null
  return { connection: picked, from: now, name: connection.name }
}

/// The Models page's rows: each installed App that can take a connection, what
/// its new chats run on, and what else they could. `apps` is the machine's list
/// ({ id, name, installed }). The choice in use is always listed, so one that
/// stopped working still says its name and its `problem`.
export function startRows({ apps, connections, sharing = null }) {
  return (apps ?? []).filter((app) => app.installed && CONNECTABLE_APPS.has(app.id)).map(({ id: app, name }) => {
    const source = defaultConnection({ app, connections })?.source ?? null
    const others = connections.filter((entry) => entry.id === source
      || (entry.enabled !== false && !voiceOnly(entry) && entry.apps?.[app] && entry.apps[app].state !== 'unsupported'))
    const choices = others.map((entry) => {
      // Turned off for this App only: choosing it here turns it on.
      const use = { ...entry.apps?.[app], enabled: true }
      const problem = sourceProblem({ app, appName: name, connection: { ...entry, apps: { ...entry.apps, [app]: use } }, sharing })
      const plan = isChatGpt(entry)
      return {
        id: entry.id,
        name: entry.name,
        detail: problem ?? (plan ? 'Pick it in each chat, so it never spends your plan unasked' : null),
        disabled: Boolean(problem || plan),
        problem,
      }
    })
    const chosen = choices.find((entry) => entry.id === source)
    return {
      app,
      name,
      source,
      value: chosen?.name ?? 'Its own models',
      problem: chosen?.problem ?? null,
      choices: [{ id: APP_SOURCE, name: 'Its own models' }, ...choices],
    }
  })
}

/// The update that makes a row of `startRows` start on `source`, as
/// { id, app }: the connection to change and what to say about the App. Null
/// when it already does.
export function startChange(row, source) {
  const next = connectionOf(source)
  if (next === row.source) return null
  return next ? { id: next, app: { enabled: true, is_default: true } } : { id: row.source, app: { is_default: false } }
}

/// What a new chat asks the machine for: { source, model? }. A machine reads a
/// missing source as "the App's default", so it is left out only where there is
/// no better answer: an RMA without connections (`older`), or a list that could
/// not be read. `connections` is null for both. A default nobody has seen yet
/// brings its own model, because the one on screen was the App's.
export function chatStart({ app, source, connections, older = false }) {
  if (connectionOf(source)) return { source }
  if (!connections) return { source: source && !older && CONNECTABLE.has(app) ? APP_SOURCE : undefined }
  if (source) return { source: APP_SOURCE }
  return defaultConnection({ app, connections }) ?? { source: APP_SOURCE }
}

// ---- the /model menu: a pick is plain text, so a row needs a typeable word ----

/// The choices `/model ` offers. App models keep their own ids; a connected
/// model reads "My server/qwen-coder", quoted when it holds a space.
export function modelChoices(items) {
  const labels = new Map()
  for (const { subgroup } of items) if (subgroup) labels.set(subgroup.id, subgroup.label)
  const word = (item) => {
    const same = [...labels.values()].filter((label) => label === item.subgroup.label).length > 1
    return `${same ? item.source : item.subgroup.label}/${item.model}`.replaceAll('"', '')
  }
  return items.filter((item) => !item.disabled && !item.action).map((item) => {
    if (!connectionOf(item.source)) return { id: item.id, name: item.name }
    const id = word(item)
    return { id, name: item.name, detail: item.subgroup.label, insertion: /\s/.test(id) ? `"${id}"` : id, row: item.id }
  })
}

/// The pick a typed `/model` argument names, or null when no row does: it is
/// then an App's own word (an alias, say) and goes to the App as typed.
export function modelFromWord(items, word) {
  const choice = modelChoices(items).find((entry) => entry.id === word)
  return choice ? pickedModel(items, choice.row ?? choice.id) : null
}

/// What a typed `/model` word means where the chat runs on `source`: a pick, or
/// { problem } when it names a source that cannot take it. The current source's
/// own models come first, and a word nobody knows stays with that source, so a
/// typing slip never sends the conversation somewhere else.
export function typedModel({ items, connections = null, source = null, word, app, appName, sharing = null, inChat = false }) {
  const current = connectionOf(source)
  const chatModels = (connection) => (connection?.models ?? []).filter(isChat)
  const here = connections?.find((entry) => entry.id === current)
  if (chatModels(here).some((model) => model.id === word)) return { model: word, source: current }
  const picked = modelFromWord(items, word)
  if (picked) return picked
  const named = (connections ?? []).filter((entry) => [entry.id, entry.name].some((name) =>
    word.toLowerCase().startsWith(`${name.toLowerCase()}/`)))
  const target = named.find((entry) => entry.id === current) ?? named[0]
  if (target) {
    const prefix = [target.id, target.name].find((name) => word.toLowerCase().startsWith(`${name.toLowerCase()}/`))
    const model = word.slice(prefix.length + 1)
    if (target.id === current && model) return { model, source: current }
    return {
      problem: sourceProblem({ app, appName, connection: target, sharing, inChat })
        ?? `${target.name} doesn't list a chat model called ${model || word}.`,
    }
  }
  return { model: word, source: current ?? APP_SOURCE }
}

// ---- collapsed sections, remembered per App on this device ----

const STORE = 'rma-model-sections'

function readStore() {
  try {
    const saved = JSON.parse(localStorage.getItem(STORE) ?? '{}')
    return saved && typeof saved === 'object' && !Array.isArray(saved) ? saved : {}
  } catch {
    return {}
  }
}

export function loadCollapsed(app) {
  const saved = readStore()[app]
  return { [APP_SECTION]: saved?.[APP_SECTION] === true, [YOUR_SECTION]: saved?.[YOUR_SECTION] === true }
}

export function saveCollapsed(app, state) {
  try {
    localStorage.setItem(STORE, JSON.stringify({ ...readStore(), [app]: state }))
  } catch {
    /* storage unavailable: the sections open as they are next time */
  }
}

/// How the sections stand when the menu opens: as they were left, except that
/// the one holding the current model is always open.
export function openingSections(saved, source) {
  return { ...saved, [connectionOf(source) ? YOUR_SECTION : APP_SECTION]: false }
}
