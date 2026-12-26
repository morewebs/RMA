import { SETTINGS_ENTRIES, dynamicEntries, settingLocation, visibleSettingGroups } from './settings-search.js'
import { SIDEBAR_TOOL_GROUPS } from './sidebar-tools.js'
import { ACTIONS, fuzzyScore, tieRule } from './shortcuts.js'
import { chatLabel } from './bot-names.js'
import { featureOn } from './features/built-in.js'
import { FEATURES } from './features/views.js'

const viewLabels = Object.fromEntries([
  ...ACTIONS.filter(({ id }) => id.startsWith('view-')).map(({ id, label }) => [id.slice(5), label]),
  ...SIDEBAR_TOOL_GROUPS.flatMap(({ items }) => items.map(({ id, label }) => [id, label])),
  ['new', 'New chat'],
  ['bots', 'Bots'],
  ['teams', 'Teams'],
  ...Object.entries(FEATURES.labels),
])

const viewTerms = {
  board: ['kanban', 'tasks', 'backlog'],
  issues: ['github', 'pull requests', 'pr'],
  bots: ['agents', 'roster'],
  skills: ['skill library'],
  plugins: ['extensions', 'marketplace'],
  machines: ['devices', 'computers'],
  automations: ['rules', 'schedule'],
  ...FEATURES.terms,
}

export const SEARCH_SCOPES = [
  { id: 'all', label: 'All' },
  { id: 'chats', label: 'Chats', sections: ['Chats', 'Archived chats', 'Messages'] },
  { id: 'workspace', label: 'Workspace', sections: ['Views', 'Projects', 'Machines', 'Board tasks', 'Bots', 'Skills', 'Automations'] },
  { id: 'settings', label: 'Settings', sections: ['Settings'] },
  { id: 'browser', label: 'Browser', sections: ['Browser'] },
  { id: 'commands', label: 'Commands', sections: ['Actions', 'Rules'] },
]

export function scopeSearchRows(scope, rows) {
  const sections = SEARCH_SCOPES.find(({ id }) => id === scope)?.sections
  return sections ? rows.filter((row) => sections.includes(row.section)) : rows
}

export function searchViewRows(ids, pluginViews = []) {
  return [
    ...ids.filter((id) => viewLabels[id] && featureOn(id)).map((id) => ({
      key: `view:${id}`,
      section: 'Views',
      name: viewLabels[id],
      terms: viewTerms[id],
      run: { view: id },
    })),
    ...pluginViews.map(({ key, title, pluginName }) => ({
      key: `view:${key}`,
      section: 'Views',
      name: title,
      sub: pluginName,
      run: { view: key },
    })),
  ]
}

const PAIRED_WEB_SETTINGS = new Set(['appearance', 'appearance-density', 'appearance-motion', 'appearance-privacy', 'appearance-sidebar-search'])

export function searchSettingRows({ mobile = false, web = false, paired = false, browser = false, archived, chats, plugins } = {}) {
  const groups = visibleSettingGroups(mobile, { web })
  const sections = new Set(groups.flatMap((group) => group.sections.map(({ id }) => id)))
  return [...SETTINGS_ENTRIES, ...dynamicEntries({ archived, chats, plugins })]
    .filter(({ key }) => !key.startsWith('keyboard-view-') || featureOn(key.slice('keyboard-view-'.length)))
    .filter(({ key, section, only, view }) => paired
      ? PAIRED_WEB_SETTINGS.has(key)
      : (view || sections.has(section)) && (only !== 'desktop' || !(mobile || web)) && (browser || (section !== 'browser' && !key.startsWith('keyboard-browser-'))))
    .map(({ key, section, label, detail, terms }) => ({
      key: `setting:${key}`,
      section: section === 'archived' && key !== section && !key.endsWith('-action') ? 'Archived chats' : 'Settings',
      name: label,
      sub: settingLocation(section, groups),
      terms: [...terms, detail],
      veiled: section === 'archived' && key !== section && !key.endsWith('-action'),
      run: { setting: { section, key } },
    }))
}

export function searchWorkspaceRows({ tasks = [], bots = [], skills = [], rules = [] } = {}) {
  const record = (view, section, id, name, terms) => ({
    key: `record:${view}:${id}`,
    section,
    name,
    terms,
    veiled: true,
    run: { view, record: id },
  })
  return [
    ...tasks.map((task) => record('board', 'Board tasks', task.id, task.title, ['board', 'backlog'])),
    ...bots.map(({ config }) => record('bots', 'Bots', config.id, config.name, [config.handle && `@${config.handle}`])),
    ...skills.map((skill) => record('skills', 'Skills', skill.id, skill.name, [skill.description])),
    ...rules.map((rule) => record('automations', 'Automations', rule.id, rule.name, ['rule', 'automation'])),
  ].filter((row) => row.run.record && row.name?.trim())
}

// Search actual user-visible messages already in the session store. The
// palette never fetches unseen transcripts or indexes tool output.
export function searchMessageRows(query, sessions, chats, limit = 40) {
  const needle = query.trim().replace(/\s+/g, ' ').toLowerCase()
  if (needle.length < 3) return []
  const rows = []
  for (const session of sessions) {
    const chat = chats?.[session.id]
    const timeline = chat?.timeline ?? []
    for (let i = timeline.length - 1; i >= 0; i--) {
      const item = timeline[i]
      if (item.kind !== 'message' || !item.id || !['user', 'agent'].includes(item.role) || typeof item.text !== 'string') continue
      const text = item.text.replace(/\s+/g, ' ').trim()
      const hit = text.toLowerCase().indexOf(needle)
      if (hit < 0) continue
      const start = Math.max(0, hit - 24)
      const end = Math.min(text.length, start + Math.max(92, needle.length + 48))
      rows.push({
        key: `message:${session.id}:${item.id}`,
        section: 'Messages',
        name: `${start > 0 ? '…' : ''}${text.slice(start, end)}${end < text.length ? '…' : ''}`,
        sub: chatLabel(session, chat),
        veiled: true,
        subVeiled: true,
        run: { chat: session.id, message: item.id },
      })
      if (rows.length >= limit) return rows
    }
  }
  return rows
}

// Let a secondary field find a row without burying a good title hit.
// Multi-word queries can combine fields, e.g. a chat title and its App.
export function rankSearchRows(query, rows) {
  const q = query.trim()
  const words = q.split(/\s+/)
  const tie = tieRule(q, (row) => row.section === 'Chats')
  const phrase = (value, field) => {
    const score = fuzzyScore(value, field)
    return score != null && score >= 800 ? score : null
  }
  return rows.map((row, index) => {
    const fields = [row.sub, ...(row.terms ?? [])].filter(Boolean)
    const label = fuzzyScore(q, row.name) ?? -Infinity
    const alias = Math.max(...fields.map((field) => (phrase(q, field) ?? -Infinity) - 240))
    const across = words.length > 1 && words.every((word) => [row.name, ...fields].some((field) => phrase(word, field) != null))
    return { row, index, score: Math.max(label, alias, across ? 620 : -Infinity) }
  })
    .filter(({ score }) => Number.isFinite(score))
    .sort((a, b) => b.score - a.score || (tie?.(a.row, b.row) ?? 0) || a.index - b.index)
    .map(({ row }) => row)
}
