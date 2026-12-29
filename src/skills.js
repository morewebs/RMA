// Cross-App SKILL.md discovery, frontmatter parsing, install draft validation,
// and daemon `/skills` adapter with safe localStorage fallback.

import { consoleError } from './error-copy.js'

export const SKILLS_STORAGE_KEY = 'openremote-skills-workspace'

export const SKILL_SCOPES = [
  { id: 'all', label: 'All scopes' },
  { id: 'global', label: 'Global' },
  { id: 'project', label: 'Project' },
]

export const STANDARD_SKILL_ROOTS = [
  '.agents/skills',
  '.claude/skills',
  '.codex/skills',
]

function defaultStorage() {
  try {
    return globalThis.localStorage ?? null
  } catch {
    return null
  }
}

function slugify(raw) {
  return (
    String(raw ?? '')
      .trim()
      .toLowerCase()
      .replace(/[^a-z0-9_-]+/g, '-')
      .replace(/^[-_]+|[-_]+$/g, '')
      .slice(0, 64) || 'custom-skill'
  )
}

/**
 * Parse YAML-like `---` frontmatter from a `SKILL.md` file (`name`,
 * `description`) and return the remaining Markdown body preview.
 */
export function parseSkillFrontmatter(markdown) {
  const src = String(markdown ?? '').replace(/\r\n/g, '\n')
  const match = /^---\n([\s\S]*?)\n---(?:\n|$)([\s\S]*)$/.exec(src)
  if (!match) {
    return { name: null, description: null, body: src.trim() }
  }
  const fields = {}
  for (const line of match[1].split('\n')) {
    const colon = line.indexOf(':')
    if (colon <= 0) continue
    const key = line.slice(0, colon).trim().toLowerCase()
    let val = line.slice(colon + 1).trim()
    if ((val.startsWith('"') && val.endsWith('"')) || (val.startsWith("'") && val.endsWith("'"))) {
      val = val.slice(1, -1)
    }
    if (key && val) fields[key] = val
  }
  return {
    name: fields.name ?? null,
    description: fields.description ?? null,
    body: match[2].trim(),
  }
}

export function normalizeSkill(raw) {
  if (!raw || typeof raw !== 'object') return null
  const id = typeof raw.id === 'string' && raw.id.trim() ? raw.id.trim() : null
  const name = typeof raw.name === 'string' && raw.name.trim() ? raw.name.trim() : id
  if (!id || !name) return null
  const scope = raw.scope === 'project' ? 'project' : 'global'
  return {
    id,
    name,
    description: typeof raw.description === 'string' ? raw.description.trim() : '',
    scope,
    root: typeof raw.root === 'string' ? raw.root.trim() : '',
    path: typeof raw.path === 'string' ? raw.path.trim() : '',
    project_id: typeof raw.project_id === 'string' && raw.project_id.trim() ? raw.project_id.trim() : null,
    enabled: raw.enabled !== false,
    body: typeof raw.body === 'string' ? raw.body.trim() : '',
    custom: Boolean(raw.custom),
    source_type: raw.source_type === 'url' ? 'url' : 'folder',
  }
}

export function filterSkills(skills = [], { scope = 'all', query = '', projectId = null } = {}) {
  const needle = String(query ?? '').trim().toLowerCase()
  return (Array.isArray(skills) ? skills : []).filter((skill) => {
    if (!skill?.id) return false
    if (scope === 'global' && skill.scope !== 'global') return false
    if (scope === 'project' && skill.scope !== 'project') return false
    if (projectId && skill.scope === 'project' && skill.project_id && skill.project_id !== projectId) {
      return false
    }
    if (!needle) return true
    return [skill.name, skill.id, skill.description, skill.root, skill.path].some(
      (value) => typeof value === 'string' && value.toLowerCase().includes(needle),
    )
  })
}

/**
 * Validate a folder-path or HTTPS-URL skill install draft before saving or
 * sending to the daemon. Refuses traversal segments, control chars, and
 * non-HTTPS remote URLs.
 */
export function validateSkillInstallDraft({
  sourceType = 'folder',
  source = '',
  name = '',
  scope = 'global',
  description = '',
  markdown = '',
} = {}) {
  const rawSource = String(source ?? '').trim()
  if (!rawSource) return { ok: false, error: 'Enter a folder path or HTTPS skill URL.' }
  if (/[\u0000-\u001F\u007F]/.test(rawSource)) {
    return { ok: false, error: 'Source path or URL must not contain control characters.' }
  }

  if (sourceType === 'url') {
    let parsed
    try {
      parsed = new URL(rawSource)
    } catch {
      return { ok: false, error: 'Enter a valid https:// URL pointing to a skill repository or SKILL.md.' }
    }
    if (parsed.protocol !== 'https:') {
      return { ok: false, error: 'Remote skill installs require an https:// URL.' }
    }
    if (parsed.username || parsed.password) {
      return { ok: false, error: 'Do not embed credentials inside a skill URL.' }
    }
  } else {
    const segs = rawSource.replace(/\\/g, '/').split('/')
    if (segs.includes('..')) {
      return { ok: false, error: "Folder path must not contain '..' traversal segments." }
    }
  }

  const parsedMd = markdown ? parseSkillFrontmatter(markdown) : { name: null, description: null, body: '' }
  const tail = rawSource.replace(/[\\/]+$/, '').split(/[\\/]/).filter(Boolean).pop() ?? 'custom-skill'
  const cleanName = String(name ?? '').trim() || parsedMd.name || tail.replace(/\.md$/i, '')
  const cleanDesc =
    String(description ?? '').trim() ||
    parsedMd.description ||
    `Installed from ${sourceType === 'url' ? 'HTTPS URL' : 'local folder'}`
  const id = slugify(`${scope}-${cleanName}`)

  return {
    ok: true,
    error: null,
    skill: normalizeSkill({
      id,
      name: cleanName,
      description: cleanDesc,
      scope: scope === 'project' ? 'project' : 'global',
      root: sourceType === 'url' ? 'remote' : rawSource,
      path: rawSource,
      enabled: true,
      body: parsedMd.body,
      custom: true,
      source_type: sourceType === 'url' ? 'url' : 'folder',
    }),
  }
}

export function toggleSkillInList(skills, skillId) {
  return (Array.isArray(skills) ? skills : []).map((skill) =>
    skill.id === skillId ? { ...skill, enabled: !skill.enabled } : skill,
  )
}

export function upsertSkillInList(skills, nextSkill) {
  const list = (Array.isArray(skills) ? skills : []).slice()
  const idx = list.findIndex((item) => item.id === nextSkill.id)
  if (idx >= 0) list[idx] = nextSkill
  else list.unshift(nextSkill)
  return list
}

export function removeSkillFromList(skills, skillId) {
  return (Array.isArray(skills) ? skills : []).filter((skill) => skill.id !== skillId)
}

export function loadLocalSkills(storage = defaultStorage()) {
  if (!storage) return []
  try {
    const parsed = JSON.parse(storage.getItem(SKILLS_STORAGE_KEY) ?? '[]')
    if (!Array.isArray(parsed)) return []
    const seen = new Set()
    const out = []
    for (const raw of parsed) {
      const clean = normalizeSkill(raw)
      if (!clean || seen.has(clean.id)) continue
      seen.add(clean.id)
      out.push(clean)
    }
    return out
  } catch {
    return []
  }
}

export function saveLocalSkills(skills, storage = defaultStorage()) {
  if (!storage) return false
  try {
    const clean = (Array.isArray(skills) ? skills : []).map(normalizeSkill).filter(Boolean)
    storage.setItem(SKILLS_STORAGE_KEY, JSON.stringify(clean))
    return true
  } catch {
    return false
  }
}

function isRouteUnavailable(err) {
  const status = err?.status ?? err?.code
  if (status === 404 || status === 405 || status === 501) return true
  const msg = String(err?.message ?? '').toLowerCase()
  return msg.includes('404') || msg.includes('not found') || msg.includes('not implemented')
}

/**
 * Daemon `/skills` adapter (`GET /skills`, `POST /skills/toggle`),
 * falling back cleanly to `localStorage` when routes are not mounted yet.
 */
/** `own` is false for another machine: what this computer keeps is not its. */
export function createSkillsClient({ api = null, storage = defaultStorage(), own = true } = {}) {
  const canCall = () => Boolean(api?.ready && typeof api.call === 'function')

  return {
    async list({ projectPath = null } = {}) {
      const local = own ? loadLocalSkills(storage) : []
      if (!canCall()) return { source: 'local-fallback', skills: local }
      try {
        const query = projectPath ? `?project=${encodeURIComponent(projectPath)}` : ''
        const res = await api.call('GET', `/skills${query}`)
        const rows = Array.isArray(res?.skills) ? res.skills : Array.isArray(res) ? res : []
        const skills = rows.map(normalizeSkill).filter(Boolean)
        return { source: 'daemon', skills }
      } catch (err) {
        if (isRouteUnavailable(err)) return { source: own ? 'local-fallback' : 'too-old', skills: local }
        throw err
      }
    },

    async toggle(skillId, enabled, currentSkills = []) {
      if (!skillId) throw consoleError('A skill id is required to change its state.')
      if (canCall()) {
        try {
          await api.call('POST', '/skills/toggle', { id: skillId, enabled: Boolean(enabled) })
          const next = (currentSkills ?? []).map((item) =>
            item.id === skillId ? { ...item, enabled: Boolean(enabled) } : item,
          )
          return { source: 'daemon', skills: next, saved: true }
        } catch (err) {
          if (!own || !isRouteUnavailable(err)) throw err
        }
      }
      if (!own) throw consoleError('This machine is not connected.')
      const next = (currentSkills ?? []).map((item) =>
        item.id === skillId ? { ...item, enabled: Boolean(enabled) } : item,
      )
      const saved = saveLocalSkills(next, storage)
      return { source: 'local-fallback', skills: next, saved }
    },
  }
}
