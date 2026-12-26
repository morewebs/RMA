// What an App's page offers, as data: the rows on it, the pages behind them,
// and what each row says is set now. Every row names its place in the App's own
// file (`path`), so a setting is one line here and no form of its own.

import { getIn, olderProviders, providersMap, setIn } from './app-settings.js'

const choice = (label, path, options, more) => ({ kind: 'choice', label, path, options, ...more })
const toggle = (label, path, more) => ({ kind: 'toggle', label, path, ...more })
const number = (label, path, placeholder, more) => ({ kind: 'number', label, path, placeholder, ...more })
const text = (label, path, placeholder, more) => ({ kind: 'text', label, path, placeholder, ...more })
const list = (label, path, placeholder, more) => ({ kind: 'list', label, path, placeholder, ...more })
const page = (id, label) => ({ kind: 'page', id, label })
const words = (names, first) => [{ id: '', label: first }, ...names.map((id) => ({ id, label: id[0].toUpperCase() + id.slice(1).toLowerCase() }))]

const EFFORTS = { xhigh: 'Extra high' }
const efforts = (names, first) => words(names, first).map((entry) => ({ ...entry, label: EFFORTS[entry.id] ?? entry.label }))

const PERMISSIONS = words(['allow', 'ask', 'deny'], 'Default')
export const OPENCODE_TOOLS = [
  ['bash', 'Run commands'], ['edit', 'Edit files'], ['write', 'Create files'], ['read', 'Read files'],
  ['glob', 'Find files'], ['grep', 'Search in files'], ['webfetch', 'Open web pages'], ['websearch', 'Search the web'],
  ['task', 'Start subagents'], ['mcp', 'Use MCP tools'],
]

const KEYS = page('keys', 'Sign-ins and keys')
const FILE = page('file', 'Config file')
const SERVER = { kind: 'server', label: 'Use your own server' }

export const APP_PAGES = {
  opencode: {
    home: [
      { title: 'Models', rows: [
        { kind: 'model', label: 'Default model', path: ['model'] },
        { kind: 'model', label: 'Titles and summaries', path: ['small_model'] },
        page('providers', 'Providers'),
        SERVER,
      ] },
      { title: 'Settings', rows: [page('context', 'Long conversations'), page('tools', 'Tools'), page('more', 'Agents and updates'), KEYS, FILE] },
    ],
    pages: {
      providers: [{ rows: [
        list('Only use these providers', ['enabled_providers'], 'Any provider'),
        list('Never use these providers', ['disabled_providers'], 'None'),
      ] }],
      context: [{ rows: [
        toggle('Compact when the context is nearly full', ['compaction', 'auto'], { on: true }),
        toggle('Compact in the background', ['compaction', 'background']),
        number('Recent tokens to keep', ['compaction', 'keep', 'tokens'], '20000'),
        number('Tokens to hold free', ['compaction', 'buffer'], '4096'),
      ] }],
      tools: [
        { title: 'Permissions', rows: OPENCODE_TOOLS.map(([id, label]) => choice(label, ['permissions', id], PERMISSIONS)) },
        { title: 'Output', rows: [
          toggle('Built-in web search', ['websearch']),
          number('Longest output, in lines', ['tool_output', 'max_lines'], '2000'),
          number('Longest output, in bytes', ['tool_output', 'max_bytes'], '51200'),
        ] },
      ],
      more: [
        { title: 'Agents', rows: [
          text('Default agent', ['default_agent'], 'build'),
          number('Subagents can nest', ['subagent_depth'], 'Default'),
          list('Instruction files', ['instructions'], 'Path to a file', { lines: true }),
          list('Plugins', ['plugins'], 'Package or path', { lines: true }),
        ] },
        { title: 'App', rows: [
          toggle('Update OpenCode automatically', ['autoupdate'], { on: true }),
          choice('Sharing', ['share'], words(['manual', 'auto', 'disabled'], 'Default')),
          choice('Snapshots', ['snapshot'], [...words(['auto', 'manual'], 'Default'), { id: 'false', label: 'Disabled', value: false }]),
          choice('Log level', ['logLevel'], words(['DEBUG', 'INFO', 'WARN', 'ERROR'], 'Default')),
        ] },
      ],
    },
  },
  pi: {
    home: [
      { title: 'Models', rows: [
        { kind: 'model', label: 'Default model', path: ['defaultModel'], provider: ['defaultProvider'] },
        choice('Thinking', ['defaultThinkingLevel'], efforts(['off', 'minimal', 'low', 'medium', 'high', 'xhigh'], 'Default')),
        page('providers', 'Providers'),
        SERVER,
      ] },
      { title: 'Settings', rows: [page('context', 'Long conversations'), page('messages', 'Messages and retries'), page('more', 'Shell and add-ons'), KEYS, FILE] },
    ],
    pages: {
      providers: [{ rows: [list('Only offer these models', ['enabledModels'], 'Every model')] }],
      context: [
        { rows: [
          toggle('Compact long conversations', ['compaction', 'enabled'], { on: true }),
          number('Recent tokens to keep', ['compaction', 'keepRecentTokens'], '20000'),
          number('Tokens to hold free', ['compaction', 'reserveTokens'], '16384'),
          toggle('Summarize branches without asking', ['branchSummary', 'skipPrompt']),
          number('Tokens to hold free for a branch summary', ['branchSummary', 'reserveTokens'], '16384'),
        ] },
        { title: 'Thinking', rows: [
          toggle('Hide thinking', ['hideThinkingBlock']),
          ...['minimal', 'low', 'medium', 'high'].map((tier) =>
            number(`Token budget, ${tier}`, ['thinkingBudgets', tier], 'Default')),
        ] },
      ],
      messages: [
        { rows: [
          choice('Messages sent while it works', ['steeringMode'], [{ id: 'one-at-a-time', label: 'One at a time' }, { id: 'all', label: 'All at once' }]),
          choice('Follow-ups', ['followUpMode'], [{ id: 'one-at-a-time', label: 'One at a time' }, { id: 'all', label: 'All at once' }]),
          choice('Transport', ['transport'], [{ id: 'sse', label: 'SSE' }, { id: 'websocket', label: 'WebSocket' }, { id: 'auto', label: 'Auto' }]),
        ] },
        { title: 'Retries', rows: [
          toggle('Retry after a passing error', ['retry', 'enabled'], { on: true }),
          number('Most attempts', ['retry', 'maxRetries'], '3'),
          number('First wait, in ms', ['retry', 'baseDelayMs'], '2000'),
          number('Longest wait, in ms', ['retry', 'maxDelayMs'], '60000'),
        ] },
      ],
      more: [
        { title: 'Shell', rows: [
          text('Shell', ['shellPath'], 'System shell'),
          text('Command prefix', ['shellCommandPrefix'], 'None'),
          toggle('Quiet startup', ['quietStartup']),
          toggle('Skill slash commands', ['enableSkillCommands'], { on: true }),
        ] },
        { title: 'Add-ons', rows: ['packages', 'extensions', 'skills', 'prompts', 'themes'].map((id) =>
          list(id[0].toUpperCase() + id.slice(1), [id], id === 'packages' ? 'Package or path' : 'Path', { lines: true })) },
      ],
    },
  },
  freehand: {
    home: [
      { title: 'Models', rows: [
        text('Default model', ['model'], 'Automatic'),
        choice('Reasoning', ['reasoning_effort'], efforts(['none', 'low', 'medium', 'high', 'xhigh', 'max'], 'Default')),
        page('providers', 'Connections'),
        SERVER,
      ] },
      { title: 'Settings', rows: [page('context', 'Conversations'), page('messages', 'Timeouts and retries'), page('more', 'Shell environment'), KEYS, FILE] },
    ],
    pages: {
      providers: [{ title: 'Without a connection', rows: [
        text('Provider', ['provider'], 'openai'),
        choice('Sign in with', ['auth'], [{ id: '', label: 'Automatic' }, { id: 'chatgpt', label: 'ChatGPT plan' }, { id: 'api_key', label: 'API key' }]),
        text('Base URL', ['api_base'], 'https://api.openai.com/v1'),
        text('Key variable', ['api_key_env'], 'OPENAI_API_KEY'),
        choice('Service tier', ['service_tier'], [{ id: '', label: 'Not set' }, ...['default', 'flex', 'priority'].map((id) => ({ id, label: id[0].toUpperCase() + id.slice(1) }))]),
        text('Model catalog URL', ['model_catalog_url'], 'None'),
      ] }],
      context: [{ rows: [
        // An object here has settings of its own, which a switch must not erase.
        toggle('Compact long conversations', ['compaction'], { on: true, inside: 'enabled' }),
        toggle('Take messages while it works', ['mid_turn_steering'], { on: true }),
        toggle('Name chats automatically', ['session_titles'], { on: true }),
      ] }],
      messages: [{ rows: [
        number('Longest command, in seconds', ['bash_timeout_s'], '120'),
        number('Request retries', ['request_max_retries'], '4'),
        number('Stream retries', ['stream_max_retries'], '5'),
        number('Quiet stream timeout, in ms', ['stream_idle_timeout_ms'], '300000'),
        number('All retries together, in seconds', ['retry_budget_s'], '300'),
        toggle('Keep reconnecting without end', ['unbounded_connection_retries']),
      ] }],
      more: [{ rows: [
        choice('Variables passed to commands', ['shell_environment_policy', 'inherit'], [{ id: '', label: 'Default' }, { id: 'all', label: 'All' }, { id: 'core', label: 'Core only' }, { id: 'none', label: 'None' }]),
        toggle('Pass on secrets too', ['shell_environment_policy', 'ignore_default_excludes'], { hint: 'Variables that look like keys are held back otherwise.' }),
        list('Never pass', ['shell_environment_policy', 'exclude'], 'Name or pattern'),
        list('Only pass', ['shell_environment_policy', 'include_only'], 'Name or pattern'),
      ] }],
    },
  },
}

/** The name of a page, as the row that leads to it has it. */
export function pageTitle(appId, id) {
  return APP_PAGES[appId]?.home.flatMap((group) => group.rows).find((row) => row.kind === 'page' && row.id === id)?.label ?? ''
}

export function toggleOn(settings, row) {
  const value = getIn(settings, row.path)
  const own = row.inside && value && typeof value === 'object' ? value[row.inside] : value
  return row.on ? own !== false : Boolean(own)
}

export function setToggle(settings, row, on) {
  const value = getIn(settings, row.path)
  const path = row.inside && value && typeof value === 'object' ? [...row.path, row.inside] : row.path
  return setIn(settings, path, on)
}

/** The choice that is set. One that this list lacks is shown as it is, never as another. */
export function chosen(settings, row) {
  const value = getIn(settings, row.path)
  if (value === undefined || value === null || typeof value === 'object') return { id: row.options[0].id, known: true }
  const known = row.options.find((option) => option.value === value || (option.value === undefined && option.id === value))
  return known ? { id: known.id, known: true } : { id: String(value), known: false }
}

export function setChoice(settings, row, id) {
  const option = row.options.find((entry) => entry.id === id)
  return setIn(settings, row.path, option?.value ?? (id === '' ? undefined : id))
}

/** A default model as one word, `provider/model`, whichever way the App keeps it. */
export function modelWord(settings, row) {
  const model = getIn(settings, row.path)
  if (typeof model !== 'string' || !model) return ''
  const provider = row.provider ? getIn(settings, row.provider) : null
  return provider ? `${provider}/${model}` : model
}

export function setModelWord(settings, row, word) {
  const clean = word.trim()
  if (!row.provider) return setIn(settings, row.path, clean || undefined)
  const cut = clean.indexOf('/')
  const provider = cut > 0 ? clean.slice(0, cut) : undefined
  return setIn(setIn(settings, row.provider, provider), row.path, clean.slice(cut > 0 ? cut + 1 : 0) || undefined)
}

const count = (n, one, many = `${one}s`) => `${n} ${n === 1 ? one : many}`
const fileName = (path) => String(path ?? '').split(/[\\/]/).pop()

/** What a page has set, in a few words for its row. Null where a word would not help. */
export function pageSummary(appId, id, { settings, modelsConfig, view }) {
  if (id === 'providers') {
    const n = Object.keys(providersMap(appId, settings, modelsConfig)).length +
      (appId === 'opencode' ? Object.keys(olderProviders(settings)).length : 0)
    if (!n) return 'None added'
    const active = appId === 'freehand' && providersMap(appId, settings)[settings?.active_connection]
    return active ? active.name || settings.active_connection : `${n} added`
  }
  if (id === 'context') {
    const row = APP_PAGES[appId].pages.context[0].rows[0]
    return toggleOn(settings, row) ? 'Compacted automatically' : 'Never compacted'
  }
  if (id === 'tools') {
    const set = OPENCODE_TOOLS.filter(([tool]) => ['allow', 'ask', 'deny'].includes(getIn(settings, ['permissions', tool]))).length
    return set ? count(set, 'permission') + ' set' : 'Default permissions'
  }
  if (id === 'keys') {
    const auth = view?.auth ?? {}
    const n = (auth.accounts?.length ?? 0) + (auth.api_keys?.length ?? 0)
    return n ? `${n} saved` : auth.chatgpt_signed_in ? 'ChatGPT' : 'None'
  }
  if (id === 'file') return fileName(view?.primary_path) || null
  return null
}
