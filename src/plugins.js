// The words the Plugins page and its Install dialog use for a plugin -
// one place, so the approval screen and the installed row never disagree.
// Pure: tested without a DOM.

export const RUNTIME_LABEL = {
  process: 'Program',
  js: 'JavaScript, sandboxed',
  wasm: 'WebAssembly, sandboxed',
  content: 'Claude plugin',
}

// Each power in plain words, as the user approves it.
export const POWER_LABEL = {
  run_programs: 'Run programs on this computer',
  read_chats: 'Read chats and project files',
  agent_tools: 'Give agents tools, and start, steer and stop chats',
  network: 'Reach the internet',
  microphone: 'Use the microphone',
}

export const POWER_SHORT = {
  run_programs: 'Runs programs',
  read_chats: 'Reads chats',
  agent_tools: 'Agent tools and chats',
  network: 'Network',
  microphone: 'Microphone',
}

// Each hook as what it lets the plugin do (contributes.hooks).
export const HOOK_LABEL = {
  turn_start: 'Reads each message before the App gets it, and can add text to it that the chat does not show',
  turn_end: 'Gets what was written and what the agent replied after each turn',
  session_start: 'Can add text the chat does not show when a conversation begins or is compacted',
  tool_start: 'Sees each tool the agent is about to use, and can stop it',
  tool_end: 'Reads what each tool gave the agent, and can replace it or add to it with text the chat does not show',
  chat_deleted: 'Is told when a chat is deleted',
  chat_rewound: 'Is told when a chat is taken back to an earlier turn',
  turn_command: 'Also hears the slash commands you send',
  turn_steer: 'Also hears messages you send while the agent works',
  turn_answer: "Also hears your answers to the agent's questions",
}

const onThisComputer = (address) => /^https?:\/\/(localhost|127\.0\.0\.1|\[::1\])(?=[:/]|$)/.test(address)

/**
 * What a plugin would start, offer, reach and hear beyond its powers and
 * hooks, a line each for the review. `reach` is the daemon's `new_reach`: what
 * the installed copy did not have, on lines of their own marked new.
 */
export function reachLines(manifest, reach) {
  const contributes = manifest?.contributes ?? {}
  const lines = []
  const split = (items, added, line) => {
    const fresh = items.filter((item) => added?.includes(item.id))
    for (const [part, isNew] of [[items.filter((item) => !fresh.includes(item)), false], [fresh, true]]) {
      if (part.length) lines.push({ text: line(part.length === 1, part.map((item) => item.label).join(', ')), isNew })
    }
  }
  if (contributes.start) {
    lines.push({
      text: 'Starts with RMA. It is also given your proxy settings, which can hold a password, and where Codex and Claude Code keep their files',
      isNew: Boolean(reach?.start),
    })
  }
  split(contributes.actions ?? [], reach?.actions, (one, names) =>
    `${one ? 'A button' : 'Buttons'} on its settings page: ${names}`)
  if (manifest?.hosts) {
    if (manifest.hosts.length === 0) {
      lines.push({ text: 'Reaches only addresses you type in its settings', isNew: false })
    }
    split(
      manifest.hosts.map((host) => ({ id: host, label: onThisComputer(host) ? `${host} (this computer)` : host })),
      reach?.hosts,
      (one, names) => `Reaches only ${one ? 'this address' : 'these addresses'}, and ones you type in its settings: ${names}`,
    )
  } else if (reach?.any_host) {
    lines.push({ text: 'Reaches any public address. The installed copy keeps to a list', isNew: true })
  }
  if (manifest?.terminal_chats) {
    lines.push({
      text: "Asks to reach chats in an App's own terminal too. That stays off until you turn it on for this plugin",
      isNew: Boolean(reach?.terminal_chats),
    })
  }
  return lines
}

// Marketplace IDs can double as labels when no display name is supplied.
export function pluginTitle(value) {
  const label = String(value ?? '').trim()
  if (!label) return ''
  const words = label.split(/[-_]+/u).filter(Boolean)
  if (words.length === 0) return ''
  if (words.length === 1 && /\p{Lu}/u.test(label) && words[0] === label) return label
  return words.map((word) => {
    const [initial, ...rest] = word
    return initial.toUpperCase() + rest.join('')
  }).join(' ')
}

export const CLAUDE_PART_LABEL = {
  skills: 'skills',
  agents: 'agents',
  commands: 'commands',
  hooks: 'hooks',
  mcp: 'MCP servers',
}

// Who a plugin is for, as the install review offers it.
export const SCOPE_LABEL = {
  global: 'Every device',
  machine: 'This computer',
  project_local: 'One project, just for you',
  project: 'One project, shared in Git',
}

// What each scope means, beside its label. Who a plugin is for never
// changes what it may do: the powers above are the same in every scope.
export const SCOPE_HINT = {
  global: 'Other devices on your account ask for review before installing.',
  machine: 'Use in all projects on this computer only.',
  project_local: 'RMA keeps the files outside the repository.',
  project: 'Adds files to .openremote/plugins for you to commit. Others review the plugin before it runs.',
}

// The scope an installed row shows; a project install names its project.
export function scopeLabel(plugin, projectName) {
  const project = projectName ? `Project ${projectName}` : 'A project'
  if (plugin.scope === 'project_local') return project
  if (plugin.scope === 'project') return `${project}, in its repo`
  return SCOPE_LABEL[plugin.scope] ?? plugin.scope
}

// The scope the review starts on: where the copy it replaces is, the
// project it was read from, every device for the account's own copy, else
// this machine - whichever the plugin allows.
export function defaultScope(staged) {
  const allowed = staged?.scopes ?? ['machine']
  const wanted =
    staged?.installed_scope ?? (staged?.for_project ? 'project' : staged?.for_account ? 'global' : 'machine')
  return allowed.includes(wanted) ? wanted : allowed.includes('machine') ? 'machine' : allowed[0]
}

// What a plugin adds to RMA, a line per kind, for the review. A
// harness a plugin drives is an App, as everywhere a person reads.
export function contributionLines(contributes) {
  const c = contributes ?? {}
  const names = (list, key) => list.map((x) => x?.[key]).filter(Boolean).join(', ')
  const lines = []
  const add = (list, one, many, key) => {
    if (list?.length) lines.push(`${list.length === 1 ? one : many}: ${names(list, key)}`)
  }
  add(c.harnesses, 'An App', 'Apps', 'name')
  add(c.tools, 'Agent tool', 'Agent tools', 'name')
  add(c.composer_inputs, 'Composer button', 'Composer buttons', 'label')
  add(c.views, 'View', 'Views', 'title')
  add(c.settings, 'Setting', 'Settings', 'label')
  add(c.actions, 'Settings page button', 'Settings page buttons', 'label')
  if (c.start) lines.push('Starts with RMA')
  for (const hook of c.hooks ?? []) lines.push(HOOK_LABEL[hook] ?? hook)
  return lines
}

// What the armed remove takes beyond this computer's copy, when it does.
export function removeScopeNote(plugin) {
  if (plugin?.scope === 'project') return "Its files leave the project's repo too, for you to commit."
  if (plugin?.scope === 'global') return 'It is removed from every device on your account.'
  return null
}

// Why a plugin waits for this computer's review: a repo's (new, or changed
// since it was approved) or the account's (not here yet, or a newer copy).
export function reviewWaitingLine(item, projectName = null) {
  if (item?.kind === 'account') {
    if (item.why === 'removed') return 'Removed on another device - it is off here until you remove it or turn it back on under Installed'
    return item.why === 'update' ? 'A newer copy is on your other devices' : 'On your other devices, not here yet'
  }
  if (item?.why === 'changed') return 'Changed in the repo since you approved it'
  return projectName ? `New in the repo of ${projectName}` : 'New in the repo'
}

// A plugin that runs programs itself - a program, or a Claude plugin's
// hooks and MCP servers - runs as the user, outside any sandbox. JS and
// WebAssembly plugins are sandboxed whatever they ask for.
export function notSandboxed(plugin) {
  return (
    (plugin.powers ?? []).includes('run_programs') &&
    (plugin.runtime === 'process' || plugin.runtime === 'content')
  )
}

// The official marketplace's id is an old product name; people read RMA.
export function marketplaceName(name) {
  return name === 'openremote' ? 'RMA official' : (name ?? '')
}

// What stands between an installed plugin's App and using it, from the
// App's own row in the daemon's capabilities; null when nothing does.
export function appNote(plugin, harnesses) {
  if (!plugin?.enabled || !plugin.harness) return null
  const app = (harnesses ?? []).find((h) => h.id === plugin.harness.id && (!h.plugin || h.plugin === plugin.id))
  if (!app) return null
  const name = app.name || pluginTitle(plugin.name)
  if (app.available === false) {
    const problem = String(app.problem ?? '').trim()
    if (!problem) return null
    // The daemon's words for a driver this kind of computer was not given.
    if (/is not in the plugin folder/.test(problem)) return `${name} does not run on this kind of computer.`
    return /[.!?]$/.test(problem) ? problem : `${problem}.`
  }
  if (app.signed_in === false) return `${name} is not signed in yet. It signs in through its own setup, in a terminal.`
  return null
}

// Where a plugin came from, in a line.
export function sourceLabel(source) {
  if (!source) return ''
  // A plugin from the account names a folder or file on another device
  // by its kind only: no path travels between devices.
  if (source.kind === 'folder') return source.path ? `Folder: ${source.path}` : 'A folder on another of your devices'
  if (source.kind === 'git') return `Git: ${source.url}`
  if (source.kind === 'archive')
    return source.location ? `Archive: ${source.location}` : 'An archive on another of your devices'
  if (source.kind === 'marketplace') {
    return source.marketplace === 'openremote' ? 'RMA official plugins' : `${source.marketplace}: ${source.from}`
  }
  return ''
}

// Plugins of one name that are on at once. Their skills and commands
// carry the same name, so a Claude chat may mix them up - the Installed
// tab and the home screen say so. Each clash: the name and its ids.
export function clashes(installed) {
  const byName = new Map()
  for (const p of installed ?? []) {
    if (!p.enabled) continue
    byName.set(p.name, [...(byName.get(p.name) ?? []), p.id])
  }
  return [...byName]
    .filter(([, ids]) => ids.length > 1)
    .map(([name, ids]) => ({ name, ids }))
}

// A catalog is stale once its copy is over a day old (or was never
// fetched). Discover fetches stale ones when it opens, and an open console
// checks those something is installed from (plugin-updates.js).
export const STALE_MS = 24 * 60 * 60 * 1000

/** The first of an icon's candidates that has not failed to decode. */
export function usableMark(marks, failed) {
  return marks.find((mark) => mark && !failed.includes(mark)) ?? null
}

export function isStale(record, now = Date.now()) {
  return Boolean(record?.enabled) && (!record.refreshed_at || now - record.refreshed_at > STALE_MS)
}

// Discover's filters: every word somewhere in the name, description,
// author, category or tags; one category; one marketplace.
export function filterEntries(entries, filters = {}) {
  const { query = '', category = '', marketplace = '' } = filters ?? {}
  const words = query.toLowerCase().split(/\s+/).filter(Boolean)
  return (entries ?? []).filter((e) => {
    if (!e) return false
    if (category && e.category !== category) return false
    if (marketplace && e.marketplace !== marketplace) return false
    if (!words.length) return true
    const tags = Array.isArray(e.tags) ? e.tags : []
    const hay = [e.name, e.display_name, e.description, e.author, e.category, ...tags]
      .filter(Boolean)
      .join(' ')
      .toLowerCase()
    return words.every((w) => hay.includes(w))
  })
}

export function categories(entries) {
  return [...new Set((entries ?? []).map((e) => e.category).filter(Boolean))].sort()
}

// Catalog and installed ids end in @marketplace. The suffix is the source
// of the listing and must never determine which mark the plugin gets.
export function resolvePluginMark(marks, id, name) {
  const slug = (value) => (value ?? '').toLowerCase().match(/[a-z0-9]+/g)?.join('-') ?? ''
  const keys = [slug(id?.split('@', 1)[0]), slug(name)]
  for (const key of keys) {
    if (Object.hasOwn(marks, key)) return marks[key]
  }
  // Integrations often add a qualifier, such as grafana-cloud-mcp. Match
  // whole words so a name such as "Asanafy" doesn't get the Asana logo.
  for (let key of keys) {
    while (key.includes('-')) {
      key = key.slice(0, key.lastIndexOf('-'))
      if (Object.hasOwn(marks, key)) return marks[key]
    }
  }
  return null
}

function titleCase(text) {
  if (!text) return ''
  return text
    .split(/[-_\s]+/)
    .filter(Boolean)
    .map((w) => w.charAt(0).toUpperCase() + w.slice(1).toLowerCase())
    .join(' ')
}

// Groups catalog into sorted category clusters. Missing or blank categories
// bucket into 'General' at the end. Categories with no entries are omitted.
export function groupEntriesByCategory(entries) {
  const map = new Map()
  for (const entry of entries ?? []) {
    if (!entry) continue
    const raw = (entry.category ?? '').trim()
    const cat = raw ? raw.toLowerCase() : 'general'
    if (!map.has(cat)) {
      map.set(cat, {
        category: cat,
        label: titleCase(cat),
        entries: [],
      })
    }
    map.get(cat).entries.push(entry)
  }
  return [...map.values()].sort((a, b) => {
    if (a.category === 'general' && b.category !== 'general') return 1
    if (b.category === 'general' && a.category !== 'general') return -1
    return a.label.localeCompare(b.label)
  })
}

// Only ambiguous names need a source line while browsing. Use the visible
// title so spelling differences in a marketplace id do not hide a collision.
export function entriesWithSharedTitles(entries) {
  const first = new Map()
  const shared = new Set()
  for (const entry of entries ?? []) {
    const title = pluginTitle(entry?.display_name ?? entry?.name).toLowerCase().replace(/\s+/g, ' ')
    if (!title) continue
    if (first.has(title)) {
      shared.add(first.get(title))
      shared.add(entry)
    } else {
      first.set(title, entry)
    }
  }
  return shared
}

// Search catalog entries by query, category, and marketplace. When a text
// query is provided, entries are scored by relevance (exact match > prefix
// match > description match > author/marketplace) with safe substring
// matching that handles regex characters without throwing. When query is
// absent, results sort alphabetically by display name.
export function searchEntries(entries, filters = {}) {
  const { query = '', category = '', marketplace = '' } = filters ?? {}
  const q = (query ?? '').trim().toLowerCase()
  const words = q.split(/\s+/).filter(Boolean)
  const catFilter = (category ?? '').trim().toLowerCase()

  const list = (entries ?? []).filter((e) => {
    if (!e) return false
    if (catFilter) {
      const eCat = (e.category ?? '').trim().toLowerCase()
      if (catFilter === 'general') {
        if (eCat && eCat !== 'general') return false
      } else if (eCat !== catFilter) {
        return false
      }
    }
    if (marketplace && e.marketplace !== marketplace) return false
    if (!words.length) return true

    const tags = Array.isArray(e.tags) ? e.tags : []
    const hay = [e.name, e.display_name, e.description, e.author, e.category, e.marketplace, ...tags]
      .filter(Boolean)
      .join(' ')
      .toLowerCase()
    return words.every((w) => hay.includes(w))
  })

  if (!q) {
    return list.sort((a, b) =>
      (a.display_name || a.name || '').localeCompare(b.display_name || b.name || ''),
    )
  }

  function score(e) {
    let s = 0
    const name = (e.name ?? '').toLowerCase()
    const disp = (e.display_name ?? '').toLowerCase()
    const desc = (e.description ?? '').toLowerCase()
    const author = (e.author ?? '').toLowerCase()
    const tags = (Array.isArray(e.tags) ? e.tags : []).map((t) => String(t).toLowerCase())

    // Exact matches
    if (name === q || disp === q) s += 1000
    // Prefix matches
    else if (name.startsWith(q) || disp.startsWith(q)) s += 500
    // Substring in name
    else if (name.includes(q) || disp.includes(q)) s += 200

    // Exact tag match
    if (tags.includes(q)) s += 150

    // Description contains full query
    if (desc.includes(q)) s += 50

    // Author match
    if (author.includes(q)) s += 30

    // Word-level scoring
    for (const w of words) {
      if (name.includes(w) || disp.includes(w)) s += 20
      if (tags.some((t) => t.includes(w))) s += 15
      if (desc.includes(w)) s += 10
    }

    return s
  }

  return list
    .map((e) => ({ entry: e, score: score(e) }))
    .sort((a, b) => {
      if (b.score !== a.score) return b.score - a.score
      const nameA = a.entry.display_name || a.entry.name || ''
      const nameB = b.entry.display_name || b.entry.name || ''
      return nameA.localeCompare(nameB)
    })
    .map((item) => item.entry)
}

// The App an installed plugin provides, by the plugin's id.
export function installedAppId(plugins, pluginId) {
  return plugins?.installed?.find((p) => p.id === pluginId)?.harness?.id
}

// A Discover entry's install, as the daemon takes it. A command entry
// stages only with the exact command the user was shown.
export function entrySource(entry, approveCommand = null) {
  return {
    kind: 'marketplace',
    marketplace: entry.marketplace,
    plugin: entry.name,
    ...(approveCommand ? { approve_command: approveCommand } : {}),
  }
}

// Where an entry stands: can't be installed, not installed, installed,
// or installed with something newer on offer.
export function entryState(entry) {
  // An installed copy is still usable even if its catalog source broke.
  // A `quiet` update goes in by itself: nothing to press.
  if (entry.installed) return entry.installable && entry.update && !entry.quiet ? 'update' : 'installed'
  return entry.installable ? 'available' : 'unavailable'
}

// When its catalog was last fetched, in a few words.
export function fetchedLabel(record, now = Date.now()) {
  if (!record?.refreshed_at) return 'Not fetched yet'
  const minutes = Math.round((now - record.refreshed_at) / 60_000)
  if (minutes < 1) return 'Fetched just now'
  if (minutes < 60) return `Fetched ${minutes} min ago`
  const hours = Math.round(minutes / 60)
  if (hours < 24) return `Fetched ${hours} h ago`
  return `Fetched ${Math.round(hours / 24)} d ago`
}

// The Install dialog's source as the daemon takes it; null until there
// is something to read.
export function sourceRequest(kind, value) {
  const v = (value ?? '').trim()
  if (!v) return null
  if (kind === 'folder') return { kind: 'folder', path: v }
  if (kind === 'git') return { kind: 'git', url: v }
  if (kind === 'archive') return { kind: 'archive', location: v }
  return null
}

// What the dialog says after an install attempt failed. The review is spent
// by then, and the dialog's own button reads the source again, so the
// sentence sends the person nowhere else.
export function installFailedNote(message) {
  const said = String(message ?? '').trim()
  const why = said || 'The install did not go through.'
  return `${why} Nothing was installed.`
}

// ---- the Installed tab's search ----
//
// Installed is where a person goes when they have ten plugins and want one,
// and it is a flat list; Discover's search only searches the catalogs. The
// rule is the rules list's rule with one difference that matters here: a word
// has to appear inside ONE of the fields an installed row prints, not anywhere
// in a joined string, so a search can never match text assembled across two
// fields whose letters happen to sit side by side on the row - the thing you
// found is then visibly the thing you found.
//
// The fields are the row's own: the plugin's name, its runtime (the chip's
// words) and its source (the folder, the repo, or the marketplace and its
// package). Nothing hidden is searched: the install id, the powers, the path
// keys and the version are all printed or not, but none of them is a name a
// person would type to find a plugin.

// A short last section can never scroll all the way to the top. Account for
// fractional scroll positions against integer clientHeight and scrollHeight.
export function activeInstalledSection(starts, top, maxScroll) {
  if (starts.length < 2 || maxScroll <= 1) return -1
  if (top >= maxScroll - 1) return starts.length - 1
  return Math.max(0, starts.findLastIndex(start => start <= top))
}

/** The line the Installed tab shows when nothing is installed yet. */
export const INSTALLED_EMPTY_NONE =
  'Nothing installed yet. Find plugins under Discover, or install one from a folder, a git repo or an archive.'

// The count at which the field carries its hint. An installed row prints a
// description, an action row, a chips row and a source line, so it is about
// twice the height of a rule row in Automations (whose hint appears at six):
// four of these fit above the fold on a laptop, and five is one before the
// list stops fitting in a glance.
export const INSTALLED_SEARCH_HINT_FROM = 5

/** The words one installed row prints, one lowercased string per field. */
export function installedFields(plugin) {
  const runtime = RUNTIME_LABEL[plugin?.runtime] ?? plugin?.runtime ?? ''
  return [plugin?.name, runtime, sourceLabel(plugin?.source)]
    .filter((field) => typeof field === 'string' && field.trim().length > 0)
    .map((field) => field.toLowerCase())
}

/** Whether one installed plugin shows what the query asks for. */
export function matchesInstalled(plugin, query) {
  const words = String(query ?? '')
    .trim()
    .toLowerCase()
    .split(/\s+/)
    .filter(Boolean)
  if (!words.length) return true
  const fields = installedFields(plugin)
  return words.every((word) => fields.some((field) => field.includes(word)))
}

/** The plugins to draw, in the order the list already had them. */
export function searchInstalled(installed, query) {
  return (Array.isArray(installed) ? installed : []).filter((plugin) => matchesInstalled(plugin, query))
}

/** The quiet line beside the field while a query is on: "3 of 12 plugins". */
export function installedCountLine(shown, total) {
  return `${shown} of ${total} plugin${total === 1 ? '' : 's'}`
}

/** The answer when a query matches nothing: it names the query. */
export function installedEmptyLine(query) {
  const words = String(query ?? '').trim()
  return words ? `No plugins match “${words}”.` : INSTALLED_EMPTY_NONE
}

/**
 * The field's hint, or '' when the list is short enough that it needs none.
 * `total` is how many plugins are installed, not how many a search shows.
 */
export function installedSearchHint(total) {
  return (total ?? 0) >= INSTALLED_SEARCH_HINT_FROM ? 'Search installed plugins' : ''
}
