// What OpenCode may do without asking, as its file keeps it: one word per tool
// under `permission`, or a table of patterns where `*` is the word for the rest.
// OpenCode 1 and 2 both read this form.

import { getIn, setIn } from './app-settings.js'

export const PERMISSION_TOOLS = [
  ['edit', 'Edit files'], ['bash', 'Run commands'], ['external_directory', 'Leave the project folder'],
  ['read', 'Read files'], ['glob', 'Find files'], ['grep', 'Search in files'],
  ['webfetch', 'Open web pages'], ['websearch', 'Search the web'],
  ['task', 'Start subagents'], ['skill', 'Use skills'], ['*', 'Everything else'],
]
export const PERMISSION_WORDS = [
  { id: '', name: 'Default' }, { id: 'allow', name: 'Allow' }, { id: 'ask', name: 'Ask' }, { id: 'deny', name: 'Deny' },
]
const PRESETS = {
  default: {},
  ask: { edit: 'ask', bash: 'ask', external_directory: 'ask' },
  read: { edit: 'deny', bash: 'deny' },
}
export const PERMISSION_PRESETS = [
  { id: 'default', name: 'Default' }, { id: 'ask', name: 'Ask first' }, { id: 'read', name: 'Read only' },
]

const isTable = (value) => Boolean(value) && typeof value === 'object' && !Array.isArray(value)

/** One tool's word, and how many patterns have a word of their own. */
export function permissionFor(settings, tool) {
  const all = settings?.permission
  const own = typeof all === 'string' ? (tool === '*' ? all : undefined) : getIn(settings, ['permission', tool])
  if (isTable(own)) return { word: own['*'] ?? '', patterns: Object.keys(own).filter((key) => key !== '*').length }
  return { word: typeof own === 'string' ? own : '', patterns: 0 }
}

/** OpenCode goes by the last rule that fits, so a new `*` goes first, where it leaves the others their say. */
export function setPermission(settings, tool, word) {
  const all = settings?.permission
  const base = typeof all === 'string' ? setIn(settings, ['permission'], { '*': all }) : settings
  const path = isTable(getIn(base, ['permission', tool])) ? ['permission', tool, '*'] : ['permission', tool]
  const holder = path.slice(0, -1)
  const table = getIn(base, holder)
  if (word && path.at(-1) === '*' && isTable(table) && !Object.hasOwn(table, '*')) return setIn(base, holder, { '*': word, ...table })
  return setIn(base, path, word || undefined)
}

/** The preset that says exactly this, or null. */
export function permissionPreset(settings) {
  const now = PERMISSION_TOOLS.map(([tool]) => permissionFor(settings, tool))
  if (now.some((each) => each.patterns)) return null
  return Object.keys(PRESETS).find((id) => PERMISSION_TOOLS.every(([tool], at) => now[at].word === (PRESETS[id][tool] ?? ''))) ?? null
}

/** Every tool as the preset has it. Patterns stay. */
export function applyPreset(settings, id) {
  return PERMISSION_TOOLS.reduce((next, [tool]) => setPermission(next, tool, PRESETS[id][tool] ?? ''), settings)
}

export const permissionsSet = (settings) => PERMISSION_TOOLS.filter(([tool]) => {
  const { word, patterns } = permissionFor(settings, tool)
  return word || patterns
}).length

/** RMA once saved the words under `permissions`, where OpenCode reads a list and skips a table. */
export function ignoredPermissions(settings) {
  const old = settings?.permissions
  return isTable(old) ? Object.keys(old).length : 0
}

export function applyIgnoredPermissions(settings) {
  const kept = setIn(settings, ['permissions'], undefined)
  return Object.entries(settings.permissions).reduce((next, [tool, word]) => {
    const known = tool === 'write' ? 'edit' : tool
    return typeof word === 'string' && !permissionFor(next, known).word ? setPermission(next, known, word) : next
  }, kept)
}

/** OpenCode 2's own list, whose rules come after these and win. */
export const laterRules = (settings) => (Array.isArray(settings?.permissions) ? settings.permissions.length : 0)
