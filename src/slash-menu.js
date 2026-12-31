// The / menu's rules. With only "/" typed it is a panel of what this chat can
// do now; with more typed it is one list of commands. Pure: tested without a
// DOM.

import { OPENREMOTE_COMMANDS, commandKind, note, shortDescription, shortHint } from './composer-menus.js'
import { nextEffortIndex } from './effort-picker.js'

// Where a command comes from, in the order the panel lists them.
const ORIGINS = ['app', 'custom', 'skill', 'plugin', 'mcp']
export const ORIGIN_LABEL = { app: null, custom: 'Custom', skill: 'Skill', plugin: 'Plugin', mcp: 'MCP' }

// What the panel has a row of its own for, so the App's word for it is not a
// second one.
const HAS_ROW = new Set(['model', 'effort', 'fast', 'permissions', 'new', 'copy', 'export'])
// What RMA does only in a chat that has begun.
const NEEDS_CHAT = new Set(OPENREMOTE_COMMANDS.filter((c) => c.chat).map((c) => c.action ?? c.name))

// Rows shown while typing. More than this is a word that is still too short.
const TYPED_ROWS = 60

const refused = (c) => c.available === false || c.route === 'refuse'

export function originOf(c) {
  if (c.source === 'mcp' || c.source === 'plugin' || c.source === 'custom') return c.source
  return commandKind(c) === 'skill' ? 'skill' : 'app'
}

function commandRow(c, group = null) {
  return {
    key: `cmd:${c.name}`,
    kind: 'command',
    group,
    label: `/${c.name}`,
    detail: shortDescription(c.description),
    hint: shortHint(c.argument_hint),
    origin: ORIGIN_LABEL[originOf(c)],
    disabled: refused(c),
    why: refused(c) ? c.why ?? 'only works in the App\'s own terminal window' : null,
    insertion: `/${c.name}`,
  }
}

function ownRow(c) {
  return {
    key: `own:${c.name}`,
    kind: 'command',
    group: null,
    label: `/${c.name}`,
    detail: c.description,
    hint: '',
    origin: null,
    disabled: false,
    why: null,
    insertion: `/${c.name}`,
  }
}

// The App's commands that this menu may show, without those RMA answers.
function known(commands, own, inChat) {
  const taken = new Set(own.map((c) => c.name))
  return commands.filter((c) => {
    if (taken.has(c.name) || commandKind(c) === 'hidden') return false
    if (!inChat && c.route === 'console' && NEEDS_CHAT.has(c.action)) return false
    // Older machines can send several copies of the same synced skill.
    taken.add(c.name)
    return true
  })
}

// The panel. `panel` holds what this message box can do: a part that is
// missing or null has no row.
export function restingRows({ panel = {}, commands = [], own = [], inChat = true, unavailable = null }) {
  const rows = []
  const action = (group, id, label, run, more) => {
    if (typeof run === 'function') rows.push({ key: `do:${id}`, kind: 'action', id, group, label, run, ...more })
  }
  action('Chat', 'revert', 'Revert turn', panel.revert)
  action('Chat', 'copy', 'Copy last answer', panel.copy)
  action('Chat', 'export', 'Export', panel.export)
  action('Chat', 'new', 'New chat', panel.newChat)
  action('Model', 'model', 'Switch model', panel.model?.open, { value: panel.model?.value ?? null })
  if (panel.effort?.tiers?.length) {
    const { tiers, value, set } = panel.effort
    rows.push({ key: 'do:effort', kind: 'slider', id: 'effort', group: 'Model', label: 'Effort', tiers, value, set })
  }
  if (panel.fast) rows.push({ key: 'do:fast', kind: 'switch', id: 'fast', group: 'Model', label: 'Fast', on: panel.fast.on === true, set: panel.fast.set })
  action('Model', 'permission', 'Permission', panel.permission?.open, { value: panel.permission?.value ?? null })

  const shown = known(commands, [], inChat)
    .filter((c) => !refused(c) && !HAS_ROW.has(c.name) && !(c.route === 'console' && HAS_ROW.has(c.action)))
  const compact = shown.find((c) => c.source === 'builtin' && c.name === 'compact')
  if (compact) rows.push(commandRow(compact, 'Commands'))
  for (const origin of ORIGINS) {
    for (const c of shown) if (c !== compact && originOf(c) === origin) rows.push(commandRow(c, 'Commands'))
  }
  // Nothing of the App's to show: RMA's own commands still work.
  if (!shown.length) for (const c of own) if (!HAS_ROW.has(c.name)) rows.push(ownRow(c))
  for (const row of rows) row.group ??= 'Commands'
  if (unavailable) rows.push(note(unavailable))
  return rows
}

// How well a command answers to what was typed: its exact name, the start of
// it, a part of it, then another name or the description. Letters that only
// appear in order somewhere do not count.
export function commandRank(query, { name, aliases = [], description = '' }) {
  const q = query.toLowerCase()
  const n = name.toLowerCase()
  if (n === q) return 4
  if (n.startsWith(q)) return 3
  if (n.includes(q)) return 2
  if ((aliases ?? []).some((alias) => alias.toLowerCase().startsWith(q))) return 1
  // One or two letters are in most sentences.
  return q.length >= 3 && (description ?? '').toLowerCase().includes(q) ? 1 : 0
}

// The list while typing. A command that cannot run here comes last, with why.
export function typedRows(query, { commands = [], own = [], inChat = true, unavailable = null }) {
  const found = [
    ...own.map((c) => ({ c, row: ownRow(c) })),
    ...known(commands, own, inChat).map((c) => ({ c, row: commandRow(c) })),
  ]
    .map((entry) => ({ ...entry, rank: commandRank(query, entry.c) }))
    .filter((entry) => entry.rank)
    .sort((a, b) => Number(a.row.disabled) - Number(b.row.disabled) || b.rank - a.rank || a.c.name.localeCompare(b.c.name))
  const rows = found.slice(0, TYPED_ROWS).map(({ c, row, rank }) => {
    // The word that matched is another name of it, so the row says which.
    const alias = rank === 1 ? (c.aliases ?? []).find((name) => name.toLowerCase().startsWith(query.toLowerCase())) : null
    return { ...row, group: 'Slash commands', also: alias ? `/${alias}` : null }
  })
  if (found.length > rows.length) rows.push(note(`${found.length - rows.length} more. Keep typing to narrow.`))
  if (unavailable) rows.push(note(unavailable))
  return rows
}

export function slashRows(query, options) {
  return query ? typedRows(query, options) : restingRows(options)
}

// The letters of a name to set in bold, past its slash.
export function boldRange(label, query) {
  const at = query ? label.slice(1).toLowerCase().indexOf(query.toLowerCase()) : -1
  return at < 0 ? null : { start: at + 1, end: at + 1 + query.length }
}

// What Left and Right do on the row the keyboard is on: the next effort, or
// null where the keys belong to the text.
export function effortStep(row, key) {
  if (row?.kind !== 'slider' || (key !== 'ArrowLeft' && key !== 'ArrowRight')) return null
  const at = row.tiers.indexOf(row.value)
  const next = nextEffortIndex(at, key, row.tiers.length)
  return { tier: next != null && next !== at ? row.tiers[next] : null }
}

// The text without the "/" that opened the menu.
export function withoutSlash(text, menu) {
  return { text: text.slice(0, menu.start) + text.slice(menu.end), caret: menu.start }
}
