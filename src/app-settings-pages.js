// What an App's page offers, as data. Every row names its place in the App's own
// file (`path`), so a setting is one line here and no form of its own. What is
// used often is on the page; the rest sits in a fold under it.
//
// `also` lists other places the App reads the same setting from. They win over
// `path` where the file has them, so a change goes to the one that is in use.

import { getIn, setIn } from './app-settings.js'
import { permissionsSet } from './app-permissions.js'

const choice = (label, path, options, more) => ({ kind: 'choice', label, path, options, ...more })
const toggle = (label, path, more) => ({ kind: 'toggle', label, path, ...more })
const number = (label, path, placeholder, more) => ({ kind: 'number', label, path, placeholder, ...more })
const text = (label, path, placeholder, more) => ({ kind: 'text', label, path, placeholder, ...more })
const list = (label, path, placeholder, more) => ({ kind: 'list', label, path, placeholder, ...more })
const model = (label, path, more) => ({ kind: 'model', label, path, ...more })
const fold = (label, about, rows) => ({ kind: 'fold', label, about, rows })
const words = (names, first) => [{ id: '', label: first }, ...names.map((id) => ({ id, label: id[0].toUpperCase() + id.slice(1).toLowerCase() }))]

const EFFORTS = { xhigh: 'Extra high' }
const efforts = (names, first) => words(names, first).map((entry) => ({ ...entry, label: EFFORTS[entry.id] ?? entry.label }))

const PROVIDERS = { kind: 'providers' }
const FILE = { kind: 'file', label: 'Config file' }

// One of OpenCode's agents. Its older files say `agent`, newer ones `agents`.
const agentModel = (label, id, none) => model(label, ['agent', id, 'model'], { also: [['agents', id, 'model']], none })
const onOff = [{ id: '', label: 'Default' }, { id: 'on', label: 'On', value: true }, { id: 'off', label: 'Off', value: false }]
const ONE_OR_ALL = [{ id: 'one-at-a-time', label: 'One at a time' }, { id: 'all', label: 'All at once' }]

export const APP_PAGES = {
  opencode: [
    { title: 'Models', rows: [
      model('Default model', ['model']),
      agentModel('Planning', 'plan', 'Same as default'),
      model('Chat titles', ['small_model'], { also: [['agents', 'title', 'model'], ['agent', 'title', 'model']] }),
      fold('Subagents', 'Models and nesting', [
        agentModel('Exploring code', 'explore', 'Same as the chat'),
        agentModel('General work', 'general', 'Same as the chat'),
        number('Subagents can nest', ['experimental', 'subagent_depth'], '1', { hint: 'How many levels deep.' }),
      ]),
    ] },
    PROVIDERS,
    { title: 'Chats', rows: [
      toggle('Compact long conversations', ['compaction', 'auto'], { on: true }),
      choice('Start chats in', ['default_agent'], agentChoices),
      toggle('Search the web', ['websearch'], { on: true, clears: true }),
      toggle('Allow undoing file changes', ['snapshot'], { on: true, also: [['snapshots']] }),
      choice('Sharing', ['share'], [{ id: '', label: 'Default' }, { id: 'manual', label: 'When I ask' }, { id: 'auto', label: 'Every chat' }, { id: 'disabled', label: 'Off' }]),
      fold('Compaction', 'Model, background and tokens', [
        agentModel('Summarize with', 'compaction', 'Same as the chat'),
        toggle('Compact in the background', ['compaction', 'background']),
        number('Recent tokens to keep', ['compaction', 'keep', 'tokens'], '20000'),
        number('Tokens to hold free', ['compaction', 'buffer'], '4096'),
      ]),
      fold('Instructions and plugins', 'Files, plugins and skills', [
        list('Instruction files', ['instructions'], 'Path to a file', { lines: true }),
        list('Plugins', ['plugins'], 'Package or path', { lines: true }),
        list('Skill folders', ['skills'], 'Path to a folder', { lines: true }),
      ]),
      fold('Code and commands', 'Formatting, shell and output', [
        choice('Format files after an edit', ['formatter'], onOff),
        choice('Check code with language servers', ['lsp'], onOff),
        text('Shell', ['shell'], 'System shell'),
        number('Longest tool output, in lines', ['tool_output', 'max_lines'], '2000'),
        number('Longest tool output, in bytes', ['tool_output', 'max_bytes'], '51200'),
      ]),
    ] },
    { title: 'Permissions', note: 'For OpenCode in a terminal. Chats in RMA use the permission picked there.', rows: [
      { kind: 'permissions', label: 'Before it acts' },
      fold('Each tool', 'Edits, commands, web and more', [{ kind: 'tools', label: 'Each tool' }]),
    ] },
    { title: 'OpenCode', rows: [
      choice('Updates', ['autoupdate'], [
        { id: '', label: 'Default' }, { id: 'auto', label: 'Install by themselves', value: true },
        { id: 'notify', label: 'Tell me' }, { id: 'disable', label: 'Off', value: false },
      ], { also: [['update']] }),
      FILE,
    ] },
  ],
  pi: [
    { title: 'Models', rows: [
      model('Default model', ['defaultModel'], { provider: ['defaultProvider'] }),
      choice('Thinking', ['defaultThinkingLevel'], efforts(['off', 'minimal', 'low', 'medium', 'high', 'xhigh'], 'Default')),
      fold('Models to offer', 'Every model', [list('Only offer these', ['enabledModels'], 'Every model')]),
    ] },
    PROVIDERS,
    { title: 'Chats', rows: [
      toggle('Compact long conversations', ['compaction', 'enabled'], { on: true }),
      toggle('Hide thinking', ['hideThinkingBlock']),
      toggle('Retry after a passing error', ['retry', 'enabled'], { on: true }),
      choice('Messages sent while it works', ['steeringMode'], ONE_OR_ALL),
      choice('Follow-ups', ['followUpMode'], ONE_OR_ALL),
      fold('Compaction', 'Tokens and branches', [
        number('Recent tokens to keep', ['compaction', 'keepRecentTokens'], '20000'),
        number('Tokens to hold free', ['compaction', 'reserveTokens'], '16384'),
        toggle('Summarize branches without asking', ['branchSummary', 'skipPrompt']),
        number('Tokens to hold free for a branch summary', ['branchSummary', 'reserveTokens'], '16384'),
      ]),
      fold('Thinking budgets', 'Tokens per level', ['minimal', 'low', 'medium', 'high'].map((tier) =>
        number(`${tier[0].toUpperCase()}${tier.slice(1)}, in tokens`, ['thinkingBudgets', tier], 'Default'))),
      fold('Retries and transport', 'Attempts, waits and connection', [
        number('Most attempts', ['retry', 'maxRetries'], '3'),
        number('First wait, in ms', ['retry', 'baseDelayMs'], '2000'),
        number('Longest wait, in ms', ['retry', 'maxDelayMs'], '60000'),
        choice('Transport', ['transport'], [{ id: 'sse', label: 'SSE' }, { id: 'websocket', label: 'WebSocket' }, { id: 'auto', label: 'Auto' }]),
      ]),
      fold('Shell', 'Program, prefix and startup', [
        text('Shell', ['shellPath'], 'System shell'),
        text('Command prefix', ['shellCommandPrefix'], 'None'),
        toggle('Quiet startup', ['quietStartup']),
      ]),
      fold('Add-ons', 'Packages, extensions, skills, prompts and themes', [
        toggle('Skill slash commands', ['enableSkillCommands'], { on: true }),
        ...['packages', 'extensions', 'skills', 'prompts', 'themes'].map((id) =>
          list(id[0].toUpperCase() + id.slice(1), [id], id === 'packages' ? 'Package or path' : 'Path', { lines: true })),
      ]),
    ] },
    { title: 'Pi Agent', rows: [FILE] },
  ],
  freehand: [
    { title: 'Models', rows: [
      text('Default model', ['model'], 'Automatic'),
      choice('Reasoning', ['reasoning_effort'], efforts(['none', 'low', 'medium', 'high', 'xhigh', 'max'], 'Default')),
      fold('Without a connection', 'Provider, address and key', [
        text('Provider', ['provider'], 'openai'),
        choice('Sign in with', ['auth'], [{ id: '', label: 'Automatic' }, { id: 'chatgpt', label: 'ChatGPT plan' }, { id: 'api_key', label: 'API key' }]),
        text('Base URL', ['api_base'], 'https://api.openai.com/v1'),
        text('Key variable', ['api_key_env'], 'OPENAI_API_KEY'),
        choice('Service tier', ['service_tier'], [{ id: '', label: 'Not set' }, ...['default', 'flex', 'priority'].map((id) => ({ id, label: id[0].toUpperCase() + id.slice(1) }))]),
        text('Model catalog URL', ['model_catalog_url'], 'None'),
      ]),
    ] },
    PROVIDERS,
    { title: 'Chats', rows: [
      // An object here has settings of its own, which a switch must not erase.
      toggle('Compact long conversations', ['compaction'], { on: true, inside: 'enabled' }),
      toggle('Take messages while it works', ['mid_turn_steering'], { on: true }),
      toggle('Name chats automatically', ['session_titles'], { on: true }),
      fold('Timeouts and retries', 'Commands, requests and streams', [
        number('Longest command, in seconds', ['bash_timeout_s'], '120'),
        number('Request retries', ['request_max_retries'], '4'),
        number('Stream retries', ['stream_max_retries'], '5'),
        number('Quiet stream timeout, in ms', ['stream_idle_timeout_ms'], '300000'),
        number('All retries together, in seconds', ['retry_budget_s'], '300'),
        toggle('Keep reconnecting without end', ['unbounded_connection_retries']),
      ]),
      fold('Shell environment', 'Variables commands can see', [
        choice('Variables passed to commands', ['shell_environment_policy', 'inherit'], [{ id: '', label: 'Default' }, { id: 'all', label: 'All' }, { id: 'core', label: 'Core only' }, { id: 'none', label: 'None' }]),
        toggle('Pass on secrets too', ['shell_environment_policy', 'ignore_default_excludes'], { hint: 'Variables that look like keys are held back otherwise.' }),
        list('Never pass', ['shell_environment_policy', 'exclude'], 'Name or pattern'),
        list('Only pass', ['shell_environment_policy', 'include_only'], 'Name or pattern'),
      ]),
    ] },
    { title: 'Freehand', rows: [FILE] },
  ],
}

/** Every setting of an App with a label, those in folds included. */
export const settingRows = (appId) => (APP_PAGES[appId] ?? []).flatMap((group) => group.rows ?? [])
  .flatMap((row) => (row.kind === 'fold' ? row.rows : [row]))

const HELPERS = new Set(['general', 'explore', 'title', 'summary', 'compaction', 'build', 'plan'])

/** The agents a chat can start in: OpenCode's two, and the person's own. */
function agentChoices(settings) {
  const own = { ...settings?.agent, ...settings?.agents }
  return [...words(['build', 'plan'], 'Default'), ...Object.keys(own)
    .filter((id) => !HELPERS.has(id) && own[id]?.mode !== 'subagent' && !own[id]?.disabled && !own[id]?.disable)
    .map((id) => ({ id, label: id }))]
}

/** Where the file keeps a setting now, or where a new one goes. */
function placeOf(settings, row) {
  const places = [...(row.also ?? []), row.path]
  return places.find((path) => getIn(settings, path) !== undefined) ??
    places.find((path) => path.length > 1 && getIn(settings, path.slice(0, -1)) !== undefined) ?? row.path
}

export const settingOf = (settings, row) => getIn(settings, placeOf(settings, row))
export const setValue = (settings, row, value) => setIn(settings, placeOf(settings, row), value)

export function toggleOn(settings, row) {
  const value = settingOf(settings, row)
  const own = row.inside && value && typeof value === 'object' ? value[row.inside] : value
  return row.on ? own !== false : Boolean(own)
}

export function setToggle(settings, row, on) {
  const value = settingOf(settings, row)
  if (row.inside && value && typeof value === 'object') return setIn(settings, [...row.path, row.inside], on)
  return setValue(settings, row, row.clears && on ? undefined : on)
}

/** The choices, and the one that is set. One that the list lacks is shown as it is, never as another. */
export function chosen(settings, row) {
  const options = typeof row.options === 'function' ? row.options(settings) : row.options
  const value = settingOf(settings, row)
  if (value === undefined || value === null) return { id: options[0].id, options }
  const known = options.find((option) => option.value === value || option.id === value)
  if (known) return { id: known.id, options }
  const id = typeof value === 'object' ? '\u0000own' : String(value)
  return { id, options: [...options, { id, label: typeof value === 'object' ? 'Set in the config file' : id }] }
}

export function setChoice(settings, row, id) {
  const { options, id: now } = chosen(settings, row)
  if (id === now) return settings
  const option = options.find((entry) => entry.id === id)
  // The other places take the word itself.
  const value = placeOf(settings, row) === row.path ? option?.value ?? id : id
  return setValue(settings, row, id === '' ? undefined : value)
}

/** A default model as one word, `provider/model`, whichever way the App keeps it. */
export function modelWord(settings, row) {
  const value = settingOf(settings, row)
  if (value?.providerID && value.model) return `${value.providerID}/${value.model}${value.variant ? `#${value.variant}` : ''}`
  if (typeof value !== 'string' || !value) return ''
  const provider = row.provider ? getIn(settings, row.provider) : null
  return provider ? `${provider}/${value}` : value
}

export function setModelWord(settings, row, word) {
  const clean = word.trim()
  if (!row.provider) return setValue(settings, row, clean || undefined)
  const cut = clean.indexOf('/')
  const provider = cut > 0 ? clean.slice(0, cut) : undefined
  return setIn(setIn(settings, row.provider, provider), row.path, clean.slice(cut > 0 ? cut + 1 : 0) || undefined)
}

/** How much of a fold is set, for its row, or what it has where nothing is. */
export function foldSummary(settings, row) {
  const n = row.rows.reduce((sum, each) => sum + (each.kind === 'tools' ? permissionsSet(settings) : settingOf(settings, each) === undefined ? 0 : 1), 0)
  return n ? `${n} set` : row.about
}
