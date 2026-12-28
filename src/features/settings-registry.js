// Feature settings: a feature folder, src/features/<id>/, may add tabs to
// Settings with a settings.js (plain data, checked here) and a Settings.jsx
// (one component per tab). src/settings-search.js joins what passes to its own
// groups, sections, rows and blurbs, so the rail, the compact directory, the
// settings search and the app-wide search list a feature's tabs and rows with
// no edit to the shared files. SettingsView draws each tab inside the same
// wrapper as its own tabs. docs/feature-settings.md is the contract.
//
// Pure: no React, no DOM, no file system, and no imports, so a feature's
// settings.js may import `row` from here without a cycle.

export const SETTINGS_EXPORTS = ['groups', 'sections', 'rows', 'blurbs', 'terms']
const REQUIRED_EXPORTS = ['sections', 'rows', 'blurbs']

export const GROUP_FIELDS = ['id', 'label', 'detail', 'phoneDetail', 'icon']
export const SECTION_FIELDS = ['id', 'label', 'group', 'phone', 'web', 'machine', 'last']
export const ROW_FIELDS = ['key', 'section', 'label', 'detail', 'terms', 'only']

// The key shapes settings-search.js builds from daemon data (`harness-<id>`,
// `mcp-<id>`, `plugin-<slug>` and so on). A feature's section may not start
// with one: a server or a plugin named like its row would answer twice.
export const DYNAMIC_KEY_PREFIXES = ['harness', 'mcp', 'archived', 'plugin', 'models', 'connection', 'keyboard']

// The groups that stay last: a feature's new groups are placed before them,
// under the Extensions heading.
export const LAST_GROUPS = ['browser', 'machine-mcp', 'connected-apps', 'support']

const ID = /^[a-z][a-z0-9]*(?:-[a-z0-9]+)*$/
const MAX_ID = 40
const MAX_GROUP_LABEL = 32
const MAX_SECTION_LABEL = 32
const MAX_GROUP_DETAIL = 80
const MAX_ROW_LABEL = 80
const MAX_DETAIL = 300
const MAX_TERM = 40
// A Phosphor component name, as @phosphor-icons/react exports it.
const ICON = /^[A-Z][A-Za-z0-9]*$/
const EM_DASH = /\u2014/

/** The desktop app, the phone app, or either of them. */
export const ROW_PLACES = ['desktop', 'phone', 'app']

/** Whether a console draws a row that is `only` for some place. An iPhone has none of the phone's yet. */
export const drawnHere = (only, { mobile = false, web = false, ios = false } = {}) => {
  if (!only) return true
  if (web || ios) return false
  return only === 'app' || (only === 'phone') === mobile
}

/**
 * One searchable row, in the shape settings-search.js indexes. `only` is one
 * of ROW_PLACES for a row its page draws only there: no search offers it
 * anywhere else.
 */
export const row = (key, section, label, detail, terms, only) => ({ key, section, label, detail, terms, ...(only && { only }) })

const isObject = (value) => value !== null && typeof value === 'object' && !Array.isArray(value)
const text = (value, max) =>
  typeof value === 'string' && value.length > 0 && value.length <= max && value.trim() === value && !EM_DASH.test(value)
const terms = (value) => Array.isArray(value) && value.every((term) => text(term, MAX_TERM))
const validId = (value) => typeof value === 'string' && value.length <= MAX_ID && ID.test(value)
const ownedBy = (id, owner) => id === owner || id.startsWith(`${owner}-`)
const saysHarness = (value) => typeof value === 'string' && /harness/i.test(value)

// What is wrong with one folder's settings, one line per problem; an empty
// list means it may join Settings. `entry` is the folder as the loaders hand
// it over: { folder, settings, hasSettings, hasSettingsView, settingsError }.
// `settings` is the module's namespace (its named exports). `hasSettingsView`
// is false when Node found no Settings.jsx beside it; the bundle cannot tell
// and leaves it undefined. A folder with neither file has nothing to check.
export function settingsProblems({ folder, settings, hasSettings, hasSettingsView, settingsError } = {}) {
  const where = `src/features/${folder}/settings.js`
  const say = (line) => `${where}: ${line}`
  if (settingsError) return [say(`could not be loaded (${settingsError})`)]
  if (!hasSettings && settings === undefined) {
    return hasSettingsView ? [`src/features/${folder}/Settings.jsx: has no settings.js to say which tabs it draws`] : []
  }
  if (!isObject(settings)) return [say('needs named exports: sections, rows and blurbs')]
  const problems = []
  if (!validId(folder)) problems.push(say(`the folder name must be lowercase words joined by hyphens, at most ${MAX_ID} characters`))
  for (const key of Object.keys(settings)) {
    if (!SETTINGS_EXPORTS.includes(key)) problems.push(say(`\`${key}\` is not a settings export`))
  }
  for (const key of REQUIRED_EXPORTS) {
    if (!Object.hasOwn(settings, key)) problems.push(say(`\`${key}\` is missing`))
  }
  const { groups = [], sections, rows, blurbs, terms: sectionTerms = {} } = settings

  // Groups: a new heading in the rail, with its glyph.
  const groupIds = []
  if (!Array.isArray(groups)) {
    problems.push(say('`groups` must be a list'))
  } else {
    groups.forEach((group, i) => {
      const at = (line) => say(`groups[${i}]: ${line}`)
      if (!isObject(group)) return problems.push(at('must be an object'))
      for (const key of Object.keys(group)) if (!GROUP_FIELDS.includes(key)) problems.push(at(`\`${key}\` is not a group field`))
      if (!validId(group.id)) problems.push(at(`\`id\` must be lowercase words joined by hyphens, at most ${MAX_ID} characters`))
      else if (!ownedBy(group.id, folder)) problems.push(at(`\`id\` "${group.id}" must be "${folder}" or start with "${folder}-"`))
      else if (groupIds.includes(group.id)) problems.push(at(`\`id\` "${group.id}" is listed twice`))
      else groupIds.push(group.id)
      if (!text(group.label, MAX_GROUP_LABEL)) problems.push(at(`\`label\` must be 1 to ${MAX_GROUP_LABEL} characters with no outer spaces and no em dash`))
      else if (saysHarness(group.label)) problems.push(at('`label` says harness; on screen it is an App'))
      if (!text(group.detail, MAX_GROUP_DETAIL)) problems.push(at(`\`detail\` must be 1 to ${MAX_GROUP_DETAIL} characters with no em dash`))
      if (Object.hasOwn(group, 'phoneDetail') && !text(group.phoneDetail, MAX_GROUP_DETAIL)) {
        problems.push(at(`\`phoneDetail\` must be 1 to ${MAX_GROUP_DETAIL} characters with no em dash`))
      }
      if (typeof group.icon !== 'string' || !ICON.test(group.icon)) problems.push(at('`icon` must be a Phosphor icon name, such as "Bell"'))
    })
  }

  // Sections: the tabs themselves.
  const sectionIds = []
  const groupsUsed = new Set()
  if (!Array.isArray(sections) || sections.length === 0) {
    if (Object.hasOwn(settings, 'sections')) problems.push(say('`sections` must be a list of at least one tab'))
  } else {
    sections.forEach((section, i) => {
      const at = (line) => say(`sections[${i}]: ${line}`)
      if (!isObject(section)) return problems.push(at('must be an object'))
      for (const key of Object.keys(section)) if (!SECTION_FIELDS.includes(key)) problems.push(at(`\`${key}\` is not a section field`))
      for (const key of ['id', 'label', 'group', 'phone']) if (!Object.hasOwn(section, key)) problems.push(at(`\`${key}\` is missing`))
      if (Object.hasOwn(section, 'id')) {
        if (!validId(section.id)) problems.push(at(`\`id\` must be lowercase words joined by hyphens, at most ${MAX_ID} characters`))
        else if (!ownedBy(section.id, folder)) problems.push(at(`\`id\` "${section.id}" must be "${folder}" or start with "${folder}-"`))
        else if (DYNAMIC_KEY_PREFIXES.some((prefix) => ownedBy(section.id, prefix))) {
          problems.push(at(`\`id\` "${section.id}" starts like the rows Settings builds from data (${DYNAMIC_KEY_PREFIXES.join(', ')})`))
        } else if (sectionIds.includes(section.id)) problems.push(at(`\`id\` "${section.id}" is listed twice`))
        else sectionIds.push(section.id)
      }
      if (Object.hasOwn(section, 'label')) {
        if (!text(section.label, MAX_SECTION_LABEL)) problems.push(at(`\`label\` must be 1 to ${MAX_SECTION_LABEL} characters with no outer spaces and no em dash`))
        else if (saysHarness(section.label)) problems.push(at('`label` says harness; on screen it is an App'))
      }
      if (Object.hasOwn(section, 'group')) {
        if (typeof section.group !== 'string' || !section.group) problems.push(at('`group` must name a settings group'))
        else groupsUsed.add(section.group)
      }
      for (const key of ['phone', 'web', 'machine', 'last']) {
        if (Object.hasOwn(section, key) && typeof section[key] !== 'boolean') problems.push(at(`\`${key}\` must be true or false`))
      }
    })
  }
  for (const id of groupIds) if (!groupsUsed.has(id)) problems.push(say(`group "${id}" holds no section`))

  // Rows: what the search finds inside the tabs.
  const keys = []
  if (Array.isArray(rows)) {
    rows.forEach((entry, i) => {
      const at = (line) => say(`rows[${i}]: ${line}`)
      if (!isObject(entry)) return problems.push(at('must be an object, as row() makes'))
      for (const key of Object.keys(entry)) if (!ROW_FIELDS.includes(key)) problems.push(at(`\`${key}\` is not a row field`))
      if (!sectionIds.includes(entry.section)) {
        problems.push(at(`\`section\` "${entry.section}" is not one of this feature's own sections`))
      } else if (!validId(entry.key) || !entry.key.startsWith(`${entry.section}-`)) {
        problems.push(at(`\`key\` must be lowercase words joined by hyphens that start with "${entry.section}-"`))
      } else if (keys.includes(entry.key)) problems.push(at(`\`key\` "${entry.key}" is listed twice`))
      else keys.push(entry.key)
      if (!text(entry.label, MAX_ROW_LABEL)) problems.push(at(`\`label\` must be 1 to ${MAX_ROW_LABEL} characters with no outer spaces and no em dash`))
      else if (saysHarness(entry.label)) problems.push(at('`label` says harness; on screen it is an App'))
      if (!text(entry.detail, MAX_DETAIL)) problems.push(at(`\`detail\` must be 1 to ${MAX_DETAIL} characters with no em dash`))
      else if (saysHarness(entry.detail)) problems.push(at('`detail` says harness; on screen it is an App'))
      if (Object.hasOwn(entry, 'only') && !ROW_PLACES.includes(entry.only)) problems.push(at('`only` may only be "desktop", "phone" or "app"'))
      if (!terms(entry.terms)) problems.push(at(`\`terms\` must be a list of search words, each 1 to ${MAX_TERM} characters`))
    })
  } else if (Object.hasOwn(settings, 'rows')) {
    problems.push(say('`rows` must be a list ([] for none)'))
  }

  // Blurbs: one line per tab, the tab's own search result.
  if (isObject(blurbs)) {
    for (const [id, line] of Object.entries(blurbs)) {
      if (!sectionIds.includes(id)) problems.push(say(`blurbs: "${id}" is not one of this feature's own sections`))
      else if (!text(line, MAX_DETAIL)) problems.push(say(`blurbs: "${id}" must be 1 to ${MAX_DETAIL} characters with no em dash`))
      else if (saysHarness(line)) problems.push(say(`blurbs: "${id}" says harness; on screen it is an App`))
    }
    for (const id of sectionIds) if (!Object.hasOwn(blurbs, id)) problems.push(say(`blurbs: "${id}" has no line`))
  } else if (Object.hasOwn(settings, 'blurbs')) {
    problems.push(say('`blurbs` must be an object of section id to one line'))
  }

  // Terms: the words that find a tab by what lives inside it.
  if (isObject(sectionTerms)) {
    for (const [id, words] of Object.entries(sectionTerms)) {
      if (!sectionIds.includes(id)) problems.push(say(`terms: "${id}" is not one of this feature's own sections`))
      else if (!terms(words)) problems.push(say(`terms: "${id}" must be a list of search words, each 1 to ${MAX_TERM} characters`))
    }
  } else {
    problems.push(say('`terms` must be an object of section id to search words'))
  }

  if (sectionIds.length && hasSettingsView === false) {
    problems.push(`src/features/${folder}/Settings.jsx: is missing; the tabs have nothing to draw`)
  }
  return problems
}

const freeze = (value) => Object.freeze(value)

/**
 * Every feature's settings that pass, in folder order, checked against the
 * console's own (`builtIn`: { groups, sections, keys }, where `keys` holds
 * every key the built-in index answers with). A feature that fails, or that
 * takes an id something else already has, is left out whole and its lines
 * land in `problems`, so a bad settings.js never takes Settings down; the
 * tests and the build refuse to ship one.
 */
export function buildSettingsRegistry(entries = [], builtIn = {}) {
  const takenGroups = new Map((builtIn.groups ?? []).map((g) => [g.id, 'Settings']))
  const takenSections = new Map((builtIn.sections ?? []).map((s) => [s.id, 'Settings']))
  const takenKeys = new Map([...(builtIn.keys ?? [])].map((key) => [key, 'Settings']))
  for (const id of takenSections.keys()) takenKeys.set(id, 'Settings')
  const allGroups = new Set(takenGroups.keys())

  const order = (entry) => String(entry?.folder)
  const sorted = [...entries]
    .filter((entry) => entry && (entry.hasSettings || entry.settings !== undefined || entry.settingsError || entry.hasSettingsView))
    .sort((a, b) => (order(a) < order(b) ? -1 : order(a) > order(b) ? 1 : 0))

  // Groups first, from every feature that passes its own checks, so a
  // feature's section may sit in a group another feature adds.
  const checked = sorted.map((entry) => ({ entry, own: settingsProblems(entry) }))
  for (const { entry, own } of checked) {
    if (own.length || !entry.settings) continue
    for (const group of entry.settings.groups ?? []) allGroups.add(group.id)
  }

  const problems = []
  const features = []
  for (const { entry, own } of checked) {
    const { folder, settings } = entry
    const where = `src/features/${folder}/settings.js`
    if (own.length || !settings) {
      problems.push(...own)
      continue
    }
    const clash = []
    const groups = settings.groups ?? []
    for (const g of groups) {
      if (takenGroups.has(g.id)) clash.push(`${where}: group "${g.id}" is taken by ${takenGroups.get(g.id)}`)
    }
    for (const s of settings.sections) {
      if (takenSections.has(s.id) || takenKeys.has(s.id)) {
        clash.push(`${where}: section "${s.id}" is taken by ${takenSections.get(s.id) ?? takenKeys.get(s.id)}`)
      }
      if (!allGroups.has(s.group)) clash.push(`${where}: section "${s.id}" names group "${s.group}", which no one declares`)
    }
    for (const r of settings.rows) {
      if (takenKeys.has(r.key)) clash.push(`${where}: row "${r.key}" is taken by ${takenKeys.get(r.key)}`)
    }
    if (clash.length) {
      problems.push(...clash)
      continue
    }
    const owner = `src/features/${folder}`
    for (const g of groups) takenGroups.set(g.id, owner)
    for (const s of settings.sections) {
      takenSections.set(s.id, owner)
      takenKeys.set(s.id, owner)
    }
    for (const r of settings.rows) takenKeys.set(r.key, owner)
    features.push(freeze({
      folder,
      groups: freeze(groups.map(({ id, label, detail, phoneDetail, icon }) =>
        freeze({ id, label, detail, ...(phoneDetail ? { phoneDetail } : {}), icon }))),
      sections: freeze(settings.sections.map(({ id, label, group, phone, web = true, machine = false, last = false }) =>
        freeze({ id, label, group, phone, web, machine, last }))),
      rows: freeze(settings.rows.map(({ key, section, label, detail, terms: words, only }) =>
        freeze(row(key, section, label, detail, freeze([...words]), only)))),
      blurbs: freeze({ ...settings.blurbs }),
      terms: freeze(Object.fromEntries(Object.entries(settings.terms ?? {}).map(([id, words]) => [id, freeze([...words])]))),
    }))
  }

  const all = (key) => freeze(features.flatMap((f) => f[key]))
  const merged = (key) => freeze(Object.assign({}, ...features.map((f) => f[key])))
  const groups = all('groups')
  return freeze({
    features: freeze(features),
    problems: freeze(problems),
    // Joins SETTING_GROUPS, before Browser (see placeGroups).
    groups,
    // Joins SECTIONS, each inside its group after the console's own tabs.
    sections: all('sections'),
    // Joins the index after the console's own rows.
    rows: all('rows'),
    blurbs: merged('blurbs'),
    terms: merged('terms'),
    // Which folder draws each tab: SettingsView finds its Settings.jsx by it.
    owners: new Map(features.flatMap((f) => f.sections.map((s) => [s.id, f.folder]))),
    // The glyph for each new group, by group id (CATEGORY_ICONS in settings-icons.js).
    icons: freeze(Object.fromEntries(groups.map((g) => [g.id, g.icon]))),
  })
}

/** The console's groups with the features' new ones before Browser and what follows it. */
export function placeGroups(builtIn, added) {
  const at = builtIn.findIndex((g) => LAST_GROUPS.includes(g.id))
  const cut = at === -1 ? builtIn.length : at
  const strip = ({ icon, ...group }) => group
  return [...builtIn.slice(0, cut), ...added.map(strip), ...builtIn.slice(cut)]
}

/**
 * Every tab in rail order: group by group, the console's own tabs first and
 * then the features' in folder order, with the ones that say `last` at the end.
 * A group's first tab is the one its rail button opens, so a feature never
 * takes that place from a built-in tab.
 */
export function placeSections(groups, builtIn, added) {
  return groups.flatMap((g) => [
    ...builtIn.filter((s) => s.group === g.id),
    ...added.filter((s) => s.group === g.id && !s.last),
    ...added.filter((s) => s.group === g.id && s.last),
  ])
}
