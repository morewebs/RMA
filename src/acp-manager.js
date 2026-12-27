// Declarative ACP App (`acp-harnesses.json`) presets, 1:1 validation matching
// `daemon/crates/openremote-acp/src/config.rs`, JSON export/import, and
// consolidated per-App-Account quota snapshot helpers.

export const ACP_HARNESSES_FILE = 'acp-harnesses.json'
export const ACP_STORAGE_KEY = 'openremote-acp-apps'

export const RESERVED_APP_IDS = Object.freeze([
  'claude',
  'codex',
  'grok',
  'pi',
  'opencode',
  'agy',
  'muse',
  'freehand',
])

export const ACP_LIMITS = Object.freeze({
  maxConfigBytes: 1024 * 1024,
  maxIdLen: 64,
  maxLabelLen: 128,
  maxCommandLen: 1024,
  maxArgs: 128,
  maxArgLen: 4096,
  maxEnvEntries: 128,
  maxEnvKeyLen: 256,
  maxEnvValLen: 32768,
  maxIconLen: 256,
})

export const ACP_PRESETS = Object.freeze([
  Object.freeze({
    id: 'opencode-acp',
    label: 'OpenCode (ACP)',
    command: 'opencode',
    args: Object.freeze(['acp']),
    env: Object.freeze({}),
    icon: 'opencode',
  }),
  Object.freeze({
    id: 'cursor-agent',
    label: 'Cursor Agent',
    command: 'cursor-agent',
    args: Object.freeze(['acp']),
    env: Object.freeze({}),
    icon: 'cursor',
  }),
  Object.freeze({
    id: 'copilot',
    label: 'GitHub Copilot',
    command: 'copilot',
    args: Object.freeze(['--acp']),
    env: Object.freeze({}),
    icon: 'copilot',
  }),
  Object.freeze({
    id: 'hermes',
    label: 'Hermes',
    command: 'hermes',
    args: Object.freeze(['acp']),
    env: Object.freeze({}),
    icon: 'hermes',
  }),
])

export const QUOTA_WARNING_PCT = 20
export const QUOTA_CRITICAL_PCT = 5

const CONTROL_CHARS = /[\u0000-\u001F\u007F]/
const WHITESPACE_CHAR = /\s/
const WINDOWS_ABS_DRIVE = /^[A-Za-z]:[\\/]/

function defaultStorage() {
  try {
    return globalThis.localStorage ?? null
  } catch {
    return null
  }
}

export function isReservedAppId(id) {
  const lower = String(id ?? '').trim().toLowerCase()
  return RESERVED_APP_IDS.includes(lower)
}

export function validateAcpId(id) {
  if (typeof id !== 'string' || id.length === 0) {
    return 'App id must not be empty.'
  }
  if (id.length > ACP_LIMITS.maxIdLen) {
    return `App id exceeds maximum length of ${ACP_LIMITS.maxIdLen} characters.`
  }
  if (isReservedAppId(id)) {
    return `App id '${id}' is reserved by a built-in App.`
  }
  if (!/^[a-z0-9]/.test(id)) {
    return `App id '${id}' must start with a lowercase ASCII letter or digit.`
  }
  if (!/^[a-z0-9][a-z0-9_-]*$/.test(id)) {
    return `App id '${id}' may only contain lowercase letters, digits, '-' and '_'.`
  }
  return null
}

export function validateAcpLabel(label) {
  if (typeof label !== 'string' || label.trim().length === 0) {
    return 'Display label must not be empty.'
  }
  if (label.length > ACP_LIMITS.maxLabelLen) {
    return `Display label exceeds maximum length of ${ACP_LIMITS.maxLabelLen} characters.`
  }
  if (CONTROL_CHARS.test(label)) {
    return 'Display label must not contain control characters.'
  }
  return null
}

export function validateAcpCommand(command) {
  if (typeof command !== 'string' || command.trim().length === 0) {
    return 'Command must not be empty.'
  }
  if (command !== command.trim()) {
    return 'Command must not have leading or trailing whitespace.'
  }
  if (command.length > ACP_LIMITS.maxCommandLen) {
    return `Command exceeds maximum length of ${ACP_LIMITS.maxCommandLen} characters.`
  }
  if (command.startsWith('-')) {
    return "Command must not start with '-'."
  }
  if (CONTROL_CHARS.test(command)) {
    return 'Command must not contain NUL or control characters.'
  }
  if (command.includes('/') || command.includes('\\')) {
    const isAbsolute =
      command.startsWith('/') || WINDOWS_ABS_DRIVE.test(command) || command.startsWith('\\\\')
    if (!isAbsolute) {
      return 'Command containing path separators must be an absolute path.'
    }
    const segments = command.split(/[\\/]/)
    if (segments.includes('..')) {
      return "Command path must not contain '..' traversal segments."
    }
  } else {
    if (command === '.' || command === '..') {
      return `Command '${command}' is not a valid executable name.`
    }
    if (command.includes(':')) {
      return 'Bare executable names must not contain colons.'
    }
  }
  return null
}

export function validateAcpArgs(args) {
  if (!Array.isArray(args)) {
    return 'Arguments must be an array of strings.'
  }
  if (args.length > ACP_LIMITS.maxArgs) {
    return `Arguments list exceeds maximum of ${ACP_LIMITS.maxArgs} entries.`
  }
  for (let i = 0; i < args.length; i++) {
    const arg = args[i]
    if (typeof arg !== 'string') {
      return `Argument #${i + 1} must be a string.`
    }
    if (arg.length > ACP_LIMITS.maxArgLen) {
      return `Argument #${i + 1} exceeds maximum length of ${ACP_LIMITS.maxArgLen} characters.`
    }
    if (arg.includes('\0') || arg.includes('\r') || arg.includes('\n')) {
      return `Argument #${i + 1} must not contain NUL or newline characters.`
    }
  }
  return null
}

export function validateAcpEnv(env) {
  if (env == null) return null
  if (typeof env !== 'object' || Array.isArray(env)) {
    return 'Environment variables must be a key-value map.'
  }
  const entries = Object.entries(env)
  if (entries.length > ACP_LIMITS.maxEnvEntries) {
    return `Environment map exceeds maximum of ${ACP_LIMITS.maxEnvEntries} entries.`
  }
  for (const [key, val] of entries) {
    if (!key || key.length > ACP_LIMITS.maxEnvKeyLen) {
      return `Environment variable name '${key}' is empty or exceeds ${ACP_LIMITS.maxEnvKeyLen} characters.`
    }
    if (key.includes('=') || CONTROL_CHARS.test(key) || WHITESPACE_CHAR.test(key)) {
      return `Environment variable name '${key}' contains invalid characters.`
    }
    if (typeof val !== 'string') {
      return `Environment value for '${key}' must be a string.`
    }
    if (val.length > ACP_LIMITS.maxEnvValLen) {
      return `Environment value for '${key}' exceeds ${ACP_LIMITS.maxEnvValLen} characters.`
    }
    if (val.includes('\0')) {
      return `Environment value for '${key}' must not contain NUL bytes.`
    }
  }
  return null
}

export function validateAcpIcon(icon) {
  if (icon == null || icon === '') return null
  if (typeof icon !== 'string' || icon.trim().length === 0) {
    return 'Icon identifier must not be blank whitespace.'
  }
  if (icon.length > ACP_LIMITS.maxIconLen) {
    return `Icon identifier exceeds maximum length of ${ACP_LIMITS.maxIconLen} characters.`
  }
  if (CONTROL_CHARS.test(icon)) {
    return 'Icon identifier must not contain control characters.'
  }
  return null
}

export function validateAcpConfig(raw, existingIds = []) {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) {
    return { ok: false, error: 'ACP App entry must be an object.', errors: { form: 'ACP App entry must be an object.' }, config: null }
  }
  const id = typeof raw.id === 'string' ? raw.id : ''
  const label = typeof raw.label === 'string' ? raw.label : ''
  const command = typeof raw.command === 'string' ? raw.command : ''
  const args = raw.args == null ? [] : raw.args
  const env = raw.env == null ? {} : raw.env
  const icon = raw.icon == null || raw.icon === '' ? null : raw.icon

  const errors = {}
  const idErr = validateAcpId(id)
  if (idErr) errors.id = idErr
  else if (existingIds.includes(id)) errors.id = `Duplicate App id '${id}'.`

  const labelErr = validateAcpLabel(label)
  if (labelErr) errors.label = labelErr

  const cmdErr = validateAcpCommand(command)
  if (cmdErr) errors.command = cmdErr

  const argsErr = validateAcpArgs(args)
  if (argsErr) errors.args = argsErr

  const envErr = validateAcpEnv(env)
  if (envErr) errors.env = envErr

  const iconErr = validateAcpIcon(icon)
  if (iconErr) errors.icon = iconErr

  const firstError = Object.values(errors)[0] ?? null
  if (firstError) {
    return { ok: false, error: firstError, errors, config: null }
  }

  const normalized = {
    id,
    label: label.trim(),
    command,
    args: [...args],
    env: { ...env },
  }
  if (icon != null) normalized.icon = icon.trim()

  return { ok: true, error: null, errors: {}, config: normalized }
}

export function validateAllAcpConfigs(list) {
  if (!Array.isArray(list)) {
    return { ok: false, error: 'ACP config must be a list of App entries.', configs: [] }
  }
  const seen = []
  const configs = []
  for (let i = 0; i < list.length; i++) {
    const res = validateAcpConfig(list[i], seen)
    if (!res.ok) {
      return { ok: false, error: `Entry #${i + 1}: ${res.error}`, configs: [] }
    }
    seen.push(res.config.id)
    configs.push(res.config)
  }
  return { ok: true, error: null, configs }
}

/**
 * Parse a shell-like argument string into an array of argument tokens.
 * Supports single and double quotes; rejects unclosed quotes.
 */
export function parseAcpArgsText(text) {
  const src = String(text ?? '')
  const out = []
  let cur = ''
  let inToken = false
  let quote = null

  for (let i = 0; i < src.length; i++) {
    const ch = src[i]
    if (quote) {
      if (ch === quote) {
        quote = null
      } else {
        cur += ch
      }
      continue
    }
    if (ch === '"' || ch === "'") {
      quote = ch
      inToken = true
      continue
    }
    if (/\s/.test(ch)) {
      if (inToken) {
        out.push(cur)
        cur = ''
        inToken = false
      }
      continue
    }
    cur += ch
    inToken = true
  }
  if (quote) {
    return { ok: false, args: [], error: 'Unclosed quote in arguments.' }
  }
  if (inToken) out.push(cur)
  return { ok: true, args: out, error: null }
}

export function formatAcpArgsText(args = []) {
  return (Array.isArray(args) ? args : [])
    .map((arg) => (/\s/.test(arg) ? `"${arg.replace(/"/g, '')}"` : arg))
    .join(' ')
}

/**
 * Parse `KEY=VALUE` lines into a flat env map. Blank lines and `#` comments
 * are skipped; invalid lines return a descriptive error.
 */
export function parseAcpEnvText(text) {
  const src = String(text ?? '').replace(/\r\n/g, '\n')
  const env = {}
  const lines = src.split('\n')
  for (let i = 0; i < lines.length; i++) {
    const raw = lines[i].trim()
    if (!raw || raw.startsWith('#')) continue
    const eq = raw.indexOf('=')
    if (eq <= 0) {
      return { ok: false, env: {}, error: `Environment line ${i + 1} must use KEY=VALUE format.` }
    }
    const key = raw.slice(0, eq).trim()
    const value = raw.slice(eq + 1)
    env[key] = value
  }
  const err = validateAcpEnv(env)
  if (err) return { ok: false, env: {}, error: err }
  return { ok: true, env, error: null }
}

export function formatAcpEnvText(env = {}) {
  if (!env || typeof env !== 'object') return ''
  return Object.entries(env)
    .map(([k, v]) => `${k}=${v}`)
    .join('\n')
}

export function exportAcpConfigJson(configs = [], { wrapped = true } = {}) {
  const clean = (Array.isArray(configs) ? configs : []).map((entry) => {
    const row = {
      id: entry.id,
      label: entry.label,
      command: entry.command,
      args: Array.isArray(entry.args) ? entry.args : [],
      env: entry.env && typeof entry.env === 'object' ? entry.env : {},
    }
    if (entry.icon) row.icon = entry.icon
    return row
  })
  return JSON.stringify(wrapped ? { harnesses: clean } : clean, null, 2)
}

/**
 * Parse `acp-harnesses.json` in either supported daemon format:
 * bare array `[...]` or wrapped `{ "harnesses": [...] }`.
 */
export function importAcpConfigJson(jsonText) {
  const text = String(jsonText ?? '').trim()
  if (!text) return { ok: false, error: 'Paste JSON content before importing.', configs: [] }
  if (text.length > ACP_LIMITS.maxConfigBytes) {
    return {
      ok: false,
      error: `Config exceeds maximum size of ${ACP_LIMITS.maxConfigBytes} bytes.`,
      configs: [],
    }
  }
  let parsed
  try {
    parsed = JSON.parse(text)
  } catch {
    return { ok: false, error: 'Invalid JSON syntax in ACP configuration.', configs: [] }
  }
  const list = Array.isArray(parsed)
    ? parsed
    : parsed && typeof parsed === 'object' && Array.isArray(parsed.harnesses)
      ? parsed.harnesses
      : null
  if (!list) {
    return {
      ok: false,
      error: 'Expected a JSON array or an object with a "harnesses" array.',
      configs: [],
    }
  }
  return validateAllAcpConfigs(list)
}

export function loadLocalAcpConfigs(storage = defaultStorage()) {
  if (!storage) return []
  try {
    const raw = storage.getItem(ACP_STORAGE_KEY)
    if (!raw) return []
    const res = importAcpConfigJson(raw)
    return res.ok ? res.configs : []
  } catch {
    return []
  }
}

export function saveLocalAcpConfigs(configs, storage = defaultStorage()) {
  if (!storage) return false
  try {
    const validated = validateAllAcpConfigs(configs)
    if (!validated.ok) return false
    storage.setItem(ACP_STORAGE_KEY, exportAcpConfigJson(validated.configs, { wrapped: true }))
    return true
  } catch {
    return false
  }
}

// --- Consolidated per-App-Account quota helpers ---

export function quotaTone(remainingPct) {
  const pct = Number(remainingPct)
  if (!Number.isFinite(pct)) return 'ok'
  if (pct <= QUOTA_CRITICAL_PCT) return 'critical'
  if (pct <= QUOTA_WARNING_PCT) return 'warning'
  return 'ok'
}

export function formatResetCountdown(resetAt, now = Date.now()) {
  if (resetAt == null || resetAt === '') return 'Reset time unavailable'
  const ts = typeof resetAt === 'number' ? resetAt : Date.parse(String(resetAt))
  if (!Number.isFinite(ts)) return 'Reset time unavailable'
  const diffMs = ts - now
  if (diffMs <= 0) return 'Reset ready'
  const totalMinutes = Math.ceil(diffMs / 60_000)
  if (totalMinutes < 60) return `Resets in ${totalMinutes}m`
  const totalHours = Math.floor(totalMinutes / 60)
  const mins = totalMinutes % 60
  if (totalHours < 24) {
    return mins > 0 ? `Resets in ${totalHours}h ${mins}m` : `Resets in ${totalHours}h`
  }
  const days = Math.floor(totalHours / 24)
  const hours = totalHours % 24
  return hours > 0 ? `Resets in ${days}d ${hours}h` : `Resets in ${days}d`
}

export function computeQuotaSnapshot(entry, now = Date.now()) {
  if (!entry || typeof entry !== 'object') return null
  const appId = String(entry.appId ?? entry.harness ?? '').trim()
  if (!appId) return null

  let remainingPct = Number(entry.remainingPct ?? entry.remaining_pct)
  if (!Number.isFinite(remainingPct)) {
    const used = Number(entry.used)
    const limit = Number(entry.limit)
    if (Number.isFinite(used) && Number.isFinite(limit) && limit > 0) {
      remainingPct = Math.round(((limit - used) / limit) * 100)
    } else {
      remainingPct = 100
    }
  }
  remainingPct = Math.max(0, Math.min(100, Math.round(remainingPct)))

  const accountId = String(entry.accountId ?? entry.account_id ?? 'default').trim() || 'default'
  const accountLabel =
    String(entry.accountLabel ?? entry.account_label ?? '').trim() ||
    (accountId === 'existing' ? 'App’s own sign-in' : accountId === 'default' ? 'Default account' : accountId)
  const windowLabel = String(entry.windowLabel ?? entry.window_label ?? 'Session window').trim() || 'Session window'
  const tone = quotaTone(remainingPct)

  return {
    id: String(entry.id ?? `${appId}:${accountId}:${windowLabel}`),
    appId,
    appName: String(entry.appName ?? entry.app_name ?? '').trim() || null,
    accountId,
    accountLabel,
    windowLabel,
    remainingPct,
    tone,
    needsAttention: tone !== 'ok',
    resetAt: entry.resetAt ?? entry.reset_at ?? null,
    resetLabel: formatResetCountdown(entry.resetAt ?? entry.reset_at ?? null, now),
    note: typeof entry.note === 'string' ? entry.note.trim() : '',
  }
}

export function summarizeQuotas(entries = [], now = Date.now()) {
  const items = (Array.isArray(entries) ? entries : [])
    .map((entry) => computeQuotaSnapshot(entry, now))
    .filter(Boolean)
  const attentionCount = items.filter((item) => item.needsAttention).length
  const lowestRemainingPct =
    items.length > 0 ? Math.min(...items.map((item) => item.remainingPct)) : null
  return { items, attentionCount, lowestRemainingPct }
}
