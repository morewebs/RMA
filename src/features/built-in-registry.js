// Built-in plugins: a feature folder, src/features/<id>/, that ships with RMA
// and that the person turns on and off beside their other plugins. A plugin.js
// (plain data, checked here) is what makes a feature one. While it is off, the
// folder's Settings tabs, view, notification kinds and sounds are off with it.
// docs/plugins/built-in.md is the contract.
//
// Pure: no React, no DOM, no file system and no imports.

export const PLUGIN_FIELDS = ['name', 'description', 'icon', 'on', 'desktop', 'kinds', 'cues']

const NAME = /^[a-z][a-z0-9]*(?:-[a-z0-9]+)*$/
const ICON = /^[A-Z][A-Za-z0-9]*$/
const EM_DASH = /\u2014/
const MAX_NAME = 32
const MAX_DESCRIPTION = 160

const text = (value, max) =>
  typeof value === 'string' && value.length > 0 && value.length <= max && value.trim() === value && !EM_DASH.test(value)
const words = (value) => Array.isArray(value) && value.every((each) => typeof each === 'string' && each.length > 0)

/**
 * What is wrong with one folder's plugin.js, one line per problem. A folder
 * without one is not a plugin and has nothing to check. `hasPluginView` is
 * false when Node found no Plugin.jsx; the bundle leaves it out.
 */
export function pluginProblems({ folder, plugin, hasPlugin, hasPluginView, pluginError } = {}) {
  const say = (line) => `src/features/${folder}/plugin.js: ${line}`
  if (pluginError) return [say(`could not be loaded (${pluginError})`)]
  if (!hasPlugin) return hasPluginView ? [`src/features/${folder}/Plugin.jsx: has no plugin.js that says what it is`] : []
  if (plugin === null || typeof plugin !== 'object' || Array.isArray(plugin)) return [say('needs a default export that is a plain object')]
  const problems = []
  if (!NAME.test(folder)) problems.push(say('the folder name must be lowercase words joined by hyphens'))
  for (const key of Object.keys(plugin)) if (!PLUGIN_FIELDS.includes(key)) problems.push(say(`\`${key}\` is not a plugin field`))
  for (const key of PLUGIN_FIELDS) if (!Object.hasOwn(plugin, key)) problems.push(say(`\`${key}\` is missing`))
  const check = (key, ok, line) => { if (Object.hasOwn(plugin, key) && !ok(plugin[key])) problems.push(say(`\`${key}\` ${line}`)) }
  check('name', (v) => text(v, MAX_NAME), `must be 1 to ${MAX_NAME} characters with no outer spaces and no em dash`)
  check('description', (v) => text(v, MAX_DESCRIPTION), `must be 1 to ${MAX_DESCRIPTION} characters with no em dash`)
  for (const key of ['name', 'description']) if (/harness/i.test(plugin[key])) problems.push(say(`\`${key}\` says harness; on screen it is an App`))
  check('icon', (v) => typeof v === 'string' && ICON.test(v), 'must be a Phosphor icon name, such as "Timer"')
  for (const key of ['on', 'desktop']) check(key, (v) => typeof v === 'boolean', 'must be true or false')
  for (const key of ['kinds', 'cues']) check(key, words, 'must be a list of ids ([] for none)')
  return problems
}

/** Every built-in plugin that passes, in folder order. One that fails is left out, so its feature stays on. */
export function buildPluginRegistry(entries = []) {
  const problems = []
  const plugins = []
  const kinds = new Map()
  const cues = new Map()
  for (const entry of [...entries].sort((a, b) => (a.folder < b.folder ? -1 : 1))) {
    const own = pluginProblems(entry)
    if (!own.length && entry.hasPlugin) {
      for (const [key, owners] of [['kinds', kinds], ['cues', cues]]) {
        for (const id of entry.plugin[key]) {
          if (owners.has(id)) own.push(`src/features/${entry.folder}/plugin.js: \`${key}\` "${id}" belongs to ${owners.get(id)}`)
        }
      }
    }
    problems.push(...own)
    if (own.length || !entry.hasPlugin) continue
    for (const id of entry.plugin.kinds) kinds.set(id, entry.folder)
    for (const id of entry.plugin.cues) cues.set(id, entry.folder)
    plugins.push(Object.freeze({ id: entry.folder, ...entry.plugin }))
  }
  return Object.freeze({
    problems: Object.freeze(problems),
    plugins: Object.freeze(plugins),
    byId: new Map(plugins.map((plugin) => [plugin.id, plugin])),
    // Which plugin a notification kind or a sound belongs to.
    kinds,
    cues,
  })
}
