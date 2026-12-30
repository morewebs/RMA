// What a model connection means in words: which Apps it works in, what went
// wrong with it, and the one thing to do next. No React and no requests, so
// every sentence a person reads here is tested as data.

import { harnessLabel } from '../harness-names.js'
import { modelMaker } from '../model-maker.js'
import { prettyModelName } from '../model-display.js'
import { CHATGPT_SIGNIN_HARNESSES } from '../harness-manager.js'
import { redactedUrl } from '../form-checks.js'

export const CHATGPT = 'chatgpt'

// The order Apps are listed in everywhere here, so a row never moves when its
// state changes. An App this build has no place for goes last, by name.
const APP_ORDER = ['claude', 'codex', 'opencode', 'kilo', 'pi', 'freehand', 'grok', 'agy', 'muse']
/** The Apps that can take a connection, so their pages can point to Models. */
export const CONNECTABLE_APPS = new Set(['claude', 'codex', 'opencode', 'kilo', 'pi', 'freehand'])

const place = (id) => {
  const at = APP_ORDER.indexOf(id)
  return at < 0 ? APP_ORDER.length : at
}

export const MODEL_TYPES = [
  { id: 'chat', name: 'Chat', heading: 'Chat models' },
  { id: 'speech_to_text', name: 'Speech to text', heading: 'Speech to text' },
  { id: 'text_to_speech', name: 'Text to speech', heading: 'Text to speech' },
]

export const isChatGpt = (connection) => connection?.kind === CHATGPT

/** The address as a row prints it: the host and any path, never a credential. */
export function shortAddress(url) {
  return redactedUrl(url).replace(/^https?:\/\//i, '').replace(/\/+$/, '')
}

/** What tells two connections with the same name apart. */
export function connectionDetail(connection) {
  return isChatGpt(connection)
    ? connection.account_label && connection.account_label !== connection.name ? connection.account_label : 'ChatGPT plan'
    : shortAddress(connection?.base_url)
}

/**
 * What its row says while it has no models and no failure to show: a plan's
 * list is on its way, and a server from an older RMA waits for a test.
 */
export function modelsToCome(connection) {
  if (connection?.models?.length || connection?.last_check?.ok === false || connection?.enabled === false) return null
  if (isChatGpt(connection)) return 'finding'
  return connection?.last_check ? null : 'untested'
}

const works = (use) => use?.state === 'ready' || use?.state === 'translated'

/** One App's state on a connection, as a sentence. */
export function appStateWords(use) {
  if (use?.state === 'ready') return 'Ready'
  if (use?.state === 'translated') return 'Ready'
  if (use?.state === 'failed') return use.reason || 'Did not work in the last check'
  if (use?.state === 'unsupported') return use.reason || 'Not supported yet'
  return 'Not tested yet'
}

/**
 * The Apps of a connection, in a fixed order. `apps` is the machine's own list
 * ({ id, name, installed }), or null while it is unknown; Apps that are not
 * installed there are left out, because nothing can run in them.
 * `chatgptSharing` is null until the machine has answered.
 */
export function appRows(connection, { apps = null, chatgptSharing = null } = {}) {
  const uses = connection?.apps ?? {}
  const known = new Map((apps ?? []).map((app) => [app.id, app]))
  const sharingOff = isChatGpt(connection) && chatgptSharing?.on === false
  return Object.entries(uses)
    .filter(([id]) => !known.has(id) || known.get(id).installed !== false)
    .map(([id, use]) => {
      const name = harnessLabel(id, apps)
      const held = sharingOff && id !== 'codex'
      const closed = held || use.state === 'unsupported'
      return {
        id,
        name,
        enabled: use.enabled === true && !held,
        // Turning one off is always possible; only turning one on is held back.
        canTurnOn: !closed,
        works: works(use) && !held,
        untested: use.state === 'untested' && !held,
        tone: held || use.state === 'failed' ? 'warn' : works(use) ? 'ok' : 'quiet',
        text: held
          ? CHATGPT_SIGNIN_HARNESSES.has(id) ? `Sign in to ChatGPT inside ${name}` : 'Not available with ChatGPT right now'
          : appStateWords(use),
      }
    })
    .sort((a, b) => place(a.id) - place(b.id) || a.name.localeCompare(b.name))
}

/** Whether it has models but none to chat with, so no App can pick one. */
export function voiceOnly(connection) {
  const models = connection?.models ?? []
  return models.length > 0 && models.every((model) => model.type && model.type !== 'chat')
}

const isChat = (model) => (model.type ?? 'chat') === 'chat'

/** The Apps a chat can be started in on this connection, now. */
export function usableApps(connection, options) {
  if (connection.enabled === false || connection.last_check?.ok === false) return []
  if (!(connection.models ?? []).some(isChat)) return []
  return appRows(connection, options).filter((row) => row.enabled && (row.works || row.untested))
}

/** The model a chat started from here opens on: one that passed its test, else the first. */
export function openingModel(connection) {
  const chat = (connection.models ?? []).filter(isChat)
  return (chat.find((model) => model.tested && model.tools !== false) ?? chat[0])?.id ?? null
}

/** The App a chat on it starts in: the first that is made for its models. */
export function startingApp(connection, options) {
  const usable = usableApps(connection, options)
  return (usable.find((app) => app.id !== 'claude' || !claudeIsBestEffort(connection)) ?? usable[0])?.id ?? null
}

const SHORT_FAILURE = { reach: 'Not answering', key: 'Key refused', models: 'No models' }

/** Its state in the few words a list has room for: { text, tone }. */
export function connectionStatus(connection, options) {
  if (connection.enabled === false) return { text: 'Off', tone: 'quiet' }
  const check = connection.last_check
  if (check?.ok === false) {
    const text = isChatGpt(connection) && check.failed_step === 'key' ? 'Sign in again' : SHORT_FAILURE[check.failed_step]
    return { text: text ?? 'Needs attention', tone: 'warn' }
  }
  const coming = modelsToCome(connection)
  if (coming) return { text: coming === 'finding' ? 'Finding models…' : 'Not tested', tone: 'quiet' }
  const count = connection.models?.length ?? 0
  if (!count) return { text: 'No models', tone: 'quiet' }
  if (voiceOnly(connection)) return { text: `${count} voice ${count === 1 ? 'model' : 'models'}`, tone: 'quiet' }
  if (!usableApps(connection, options).length) return { text: 'Off in every App', tone: 'quiet' }
  return { text: `${count} ${count === 1 ? 'model' : 'models'}`, tone: 'quiet' }
}

/**
 * The servers one App runs on, or could, as rows of its page. Codex shows its
 * ChatGPT plans as accounts; in another App one is a source like any server.
 */
export function serverRows(connections, app, { chatgptSharing = null, ...options } = {}) {
  return (connections ?? []).filter((connection) => {
    const use = connection.apps?.[app.id]
    if (!use || use.state === 'unsupported' || voiceOnly(connection)) return false
    return !isChatGpt(connection) || (app.id !== 'codex' && use.enabled === true && chatgptSharing?.on !== false)
  }).map((connection) => {
    const use = connection.apps[app.id]
    const status = connection.enabled !== false && connection.last_check?.ok !== false && use.enabled !== true
      ? { text: `Off in ${app.name}`, tone: 'quiet' }
      : connectionStatus(connection, { chatgptSharing, ...options })
    return {
      id: connection.id,
      name: connection.name,
      detail: [connectionDetail(connection), use.enabled && use.is_default ? 'New chats start here' : null].filter(Boolean).join(' · '),
      status,
    }
  })
}

/**
 * What stands in the way of using a connection, or null when nothing does:
 * { text, detail, tone, action }. `action` is a key of ACTION_WORDS.
 */
export function connectionTrouble(connection, options) {
  if (connection.enabled === false) return { text: 'Turned off', detail: null, tone: 'quiet', action: 'enabled' }
  const failure = connectionFailure(connection)
  if (failure) return { text: failure.title, detail: failure.detail, tone: 'warn', action: failure.action }
  const coming = modelsToCome(connection)
  if (coming === 'finding') return { text: 'Finding its models…', detail: null, tone: 'quiet', action: null }
  if (coming) return { text: 'Test it to see its models.', detail: null, tone: 'quiet', action: 'test' }
  if (!connection.models?.length) return { text: 'It has no models.', detail: null, tone: 'quiet', action: 'test' }
  if (!voiceOnly(connection) && !usableApps(connection, options).length) {
    return { text: 'Not turned on in any App.', detail: null, tone: 'quiet', action: 'apps' }
  }
  return null
}

// The machine's plain words for a failed step say what our title says already.
const RESTATES = /^(?:(?:the|this|that) (?:server|key|model) )(?:isn't answering|is not answering|did not answer|didn't answer|refused the key|was refused|lists no models|can chat but can't edit files)\.?$/i

/**
 * What a failed step means and the one action that answers it. `action` is
 * retry, key, model or signin. `detail` is the machine's own words, or our
 * advice when it sent none.
 */
export function failureCopy({ step, name = 'This server', model = null, message = null, kind = 'server', hasKey = true }) {
  const said = typeof message === 'string' && message.trim() && !RESTATES.test(message.trim()) ? message.trim() : null
  if (kind === CHATGPT && step === 'key') {
    return { title: 'ChatGPT needs you to sign in again.', detail: said, action: 'signin' }
  }
  switch (step) {
    case 'reach':
      return { title: `${name} isn't answering.`, detail: said ?? 'Check that it is running and that the address is right.', action: 'retry' }
    case 'key':
      // Nothing was sent to refuse; the title says all of the machine's own words.
      if (!hasKey) return { title: `${name} needs a key.`, detail: said && !/needs a key/i.test(said) ? said : null, action: 'key' }
      return { title: `${name} refused the key.`, detail: said, action: 'key' }
    case 'models':
      return { title: `${name} didn't list any models.`, detail: said ?? 'Add a model to the server, then try again.', action: 'retry' }
    case 'reply':
      return { title: `${model ?? 'The test model'} didn't reply.`, detail: said ?? 'Another model on this server may work.', action: 'model' }
    case 'tools':
      return { title: "This model can chat but can't edit files.", detail: said ?? 'Pick a model that can use tools.', action: 'model' }
    default:
      return { title: `${name} didn't pass its last check.`, detail: said, action: 'retry' }
  }
}

export const ACTION_WORDS = {
  retry: 'Try again',
  key: 'Replace key',
  model: 'Choose another model',
  signin: 'Sign in again',
  enabled: 'Turn on',
  test: 'Test',
  apps: 'Choose Apps',
}

/** The words on the button for `action`; a server without a key has none to replace. */
export function actionWords(action, connection) {
  return action === 'key' && connection?.has_key === false ? 'Add a key' : ACTION_WORDS[action]
}

export function connectionFailure(connection) {
  const check = connection?.last_check
  if (!check || check.ok !== false) return null
  return failureCopy({ step: check.failed_step, name: connection.name, message: check.message, kind: connection.kind, hasKey: connection.has_key !== false })
}

// The gateway's sentence for a plan that ran out (wire/error.rs). An App may
// put its own words around it.
const PLAN_LIMIT = "You've reached your ChatGPT plan limit."

/** Whether a chat's last turn ended because its ChatGPT plan ran out. */
export function hitPlanLimit(connection, timeline) {
  const last = timeline?.at(-1)
  return isChatGpt(connection) && last?.turnEnd === 'failed' && String(last.text ?? '').includes(PLAN_LIMIT)
}

/**
 * What puts a chat's failing source right: retry, key or signin, or null when
 * only another model helps. `appId` is the App of the chat.
 */
export function sourceRepair(connection, appId) {
  if (connection?.enabled === false || connection?.apps?.[appId]?.state !== 'failed') return null
  const action = connectionFailure(connection)?.action
  return action && action !== 'model' ? action : null
}

/**
 * What a finished test of one model says on that model's row: { state, text,
 * detail }. `failed` is the step it stopped at, or null after a pass.
 */
export function modelTestResult(failed) {
  if (!failed) return { state: 'ok', text: 'Works', detail: null }
  if (failed.id === 'tools') return { state: 'failed', text: "Can't edit files", detail: 'It can chat, but it did not use the test tool.' }
  return { state: 'failed', text: SHORT_FAILURE[failed.id] ?? 'No reply', detail: failed.message ?? null }
}

/** The models in type order, each type under its own heading; empty types are left out. */
export function modelGroups(models, query = '') {
  const needle = query.trim().toLowerCase()
  const list = (models ?? []).filter((model) =>
    !needle || `${model.name ?? ''} ${model.id}`.toLowerCase().includes(needle))
  return MODEL_TYPES
    .map((type) => ({ ...type, models: list.filter((model) => (model.type ?? 'chat') === type.id) }))
    .filter((group) => group.models.length)
}

/** What is worth knowing about a model before picking it. What is not known is left out, never guessed. */
export function modelFacts(model) {
  if (model.type && model.type !== 'chat') return ''
  const facts = []
  if (model.tools === false) facts.push('Can chat but not edit files')
  if (model.context > 0) facts.push(`${contextWords(model.context)} context`)
  if (model.images) facts.push('Images')
  return facts.join(' · ')
}

export function contextWords(tokens) {
  if (tokens >= 1000000) return `${Number((tokens / 1000000).toFixed(1))}M`
  if (tokens >= 1000) return `${Math.round(tokens / 1000)}K`
  return String(tokens)
}

/**
 * Whether Claude Code would run something other than Claude through this. It
 * is said before the switch is on too, so turning it on adds no line.
 */
export function claudeIsBestEffort(connection) {
  if (!connection?.apps?.claude || connection.apps.claude.state === 'unsupported') return false
  return (connection.models ?? []).some((model) =>
    (model.type ?? 'chat') === 'chat' && modelMaker(null, model.id, model.name) !== 'claude')
}

/**
 * Whether turning `appId` on has to show the ChatGPT disclosure first: a
 * ChatGPT connection, an App other than Codex, and no other App on yet.
 */
export function needsChatGptDisclosure(connection, appId, turningOn) {
  if (!turningOn || !isChatGpt(connection) || appId === 'codex') return false
  return !Object.entries(connection.apps ?? {}).some(([id, use]) => id !== 'codex' && use.enabled)
}

/**
 * The Codex account a new ChatGPT sign-in should use: one RMA made earlier
 * whose sign-in was never finished, or null to make a new one. Without this,
 * each cancelled attempt would leave another empty account behind.
 */
export function unfinishedPlanAccount(accounts, connections) {
  const taken = new Set((connections ?? []).map((entry) => entry.id))
  return (accounts ?? []).find((account) =>
    account.status !== 'ready' && !taken.has(account.id) && /^ChatGPT(?: \d+)?$/.test(account.label ?? '')) ?? null
}

/** The first free name: ChatGPT, then ChatGPT 2. */
export function planAccountName(accounts) {
  const names = new Set((accounts ?? []).map((account) => account.label))
  let name = 'ChatGPT'
  for (let n = 2; names.has(name); n += 1) name = `ChatGPT ${n}`
  return name
}

const choiceId = (connectionId, model) => JSON.stringify([connectionId, model])
export const readChoiceId = (id) => {
  const [connection_id, model] = JSON.parse(id)
  return { connection_id, model }
}

/**
 * The models that can take a voice job, as picker rows. The chosen one stays
 * in the list when its connection is off, failing or gone, and says so: a
 * default that silently vanished would read as "Not set".
 */
export function voiceChoices(connections, kind, choice = null) {
  const rows = (connections ?? []).flatMap((connection) =>
    (connection.models ?? [])
      .filter((model) => model.type === kind)
      .map((model) => {
        const off = connection.enabled === false
        const failed = connection.last_check?.ok === false
        return {
          id: choiceId(connection.id, model.id),
          name: model.name || model.id,
          detail: off ? `${connection.name} · Off` : failed ? `${connection.name} · Needs attention` : connection.name,
          disabled: off || failed,
        }
      }))
  if (!choice) return { rows, selected: null }
  const id = choiceId(choice.connection_id, choice.model)
  const selected = rows.find((row) => row.id === id) ?? {
    id,
    name: choice.model,
    detail: connections?.find((entry) => entry.id === choice.connection_id)?.name ?? 'Its connection was removed',
    disabled: true,
    missing: true,
  }
  return { rows: selected.missing ? [selected, ...rows] : rows, selected }
}

const LOCAL_SERVERS = [{ name: 'Ollama', port: '11434' }, { name: 'LM Studio', port: '1234' }]

/** The usual servers of this computer that are not added yet, by name. */
export function localServersLeft(connections) {
  const added = new Set((connections ?? []).map((entry) =>
    String(entry.base_url ?? '').match(/^(?:https?:\/\/)?(?:localhost|127\.0\.0\.1|\[::1\]):(\d+)(?:\/|$)/i)?.[1]))
  return LOCAL_SERVERS.filter((server) => !added.has(server.port)).map((server) => server.name)
}
