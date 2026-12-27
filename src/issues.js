// GitHub & Linear Issues / PR CI Checks logic, prompt builders, and daemon
// `/github/*` client adapter with graceful `gh` missing / unmounted handling.

import { carryAppDraft } from './app-selection.js'

export const ISSUE_TABS = [
  { id: 'issues', label: 'Issues' },
  { id: 'prs', label: 'Pull requests' },
]

export const ISSUE_STATES = [
  { id: 'open', label: 'Open' },
  { id: 'closed', label: 'Closed' },
  { id: 'all', label: 'All' },
]

export const ISSUE_SOURCES = [
  { id: 'all', label: 'All sources' },
  { id: 'github', label: 'GitHub' },
  { id: 'linear', label: 'Linear' },
]

function cleanString(value) {
  return typeof value === 'string' ? value.trim() : ''
}

export function safeExternalUrl(raw) {
  const value = cleanString(raw)
  if (!value || /[\u0000-\u001F\u007F]/.test(value)) return ''
  try {
    const parsed = new URL(value)
    if (parsed.protocol !== 'https:' && parsed.protocol !== 'http:') return ''
    return parsed.href
  } catch {
    return ''
  }
}

function normalizeLabels(rawLabels) {
  if (!Array.isArray(rawLabels)) return []
  const seen = new Set()
  const out = []
  for (const item of rawLabels) {
    const name = typeof item === 'string' ? item.trim() : cleanString(item?.name)
    if (!name) continue
    const lower = name.toLowerCase()
    if (seen.has(lower)) continue
    seen.add(lower)
    out.push(name)
  }
  return out
}

function normalizeState(rawState, merged = false) {
  if (merged) return 'merged'
  const s = cleanString(rawState).toLowerCase()
  if (s === 'merged') return 'merged'
  if (s === 'closed' || s === 'done' || s === 'completed' || s === 'canceled' || s === 'cancelled') {
    return 'closed'
  }
  return 'open'
}

function normalizeAuthor(raw) {
  if (typeof raw === 'string') return raw.trim()
  if (raw && typeof raw === 'object') {
    return cleanString(raw.login) || cleanString(raw.name) || cleanString(raw.username)
  }
  return ''
}

export function normalizeCheck(raw, index = 0) {
  if (!raw || typeof raw !== 'object') return null
  const name = cleanString(raw.name) || cleanString(raw.context) || `Check ${index + 1}`
  const rawConclusion = cleanString(raw.conclusion || raw.bucket || raw.state || raw.status).toLowerCase()
  let status = 'pending'
  if (['success', 'pass', 'passing', 'passed', 'neutral'].includes(rawConclusion)) {
    status = 'passing'
  } else if (
    ['failure', 'fail', 'failing', 'failed', 'error', 'timed_out', 'action_required', 'startup_failure', 'cancelled', 'canceled'].includes(
      rawConclusion,
    )
  ) {
    status = 'failing'
  } else if (['skipped'].includes(rawConclusion)) {
    status = 'skipped'
  }
  return {
    id: cleanString(raw.id) || `${name}-${index}`,
    name,
    status,
    conclusion: rawConclusion || status,
    detailsUrl: safeExternalUrl(raw.details_url || raw.detailsUrl || raw.link || raw.url),
    summary: cleanString(raw.summary || raw.output || raw.description),
  }
}

export function normalizeReviewComment(raw, index = 0) {
  if (!raw || typeof raw !== 'object') return null
  const body = cleanString(raw.body || raw.text)
  if (!body) return null
  const lineNum = Number(raw.line ?? raw.original_line ?? raw.position)
  return {
    id: cleanString(raw.id) || `comment-${index}`,
    author: normalizeAuthor(raw.author ?? raw.user) || 'reviewer',
    path: cleanString(raw.path || raw.file),
    line: Number.isFinite(lineNum) && lineNum > 0 ? Math.trunc(lineNum) : null,
    body,
    createdAt: cleanString(raw.created_at || raw.createdAt || raw.updated_at || raw.updatedAt),
    url: safeExternalUrl(raw.url || raw.html_url),
    resolved: raw.resolved === true,
    outdated: raw.outdated === true,
  }
}

/** The comments that still ask for something: a resolved thread does not. */
export const openComments = (comments) => (comments ?? []).filter((comment) => !comment.resolved)

export function normalizeIssue(raw) {
  if (!raw || typeof raw !== 'object') return null
  const title = cleanString(raw.title)
  if (!title) return null
  const source = cleanString(raw.source).toLowerCase() === 'linear' ? 'linear' : 'github'
  const number = Number.isFinite(Number(raw.number)) && Number(raw.number) > 0 ? Math.trunc(Number(raw.number)) : null
  const identifier = cleanString(raw.identifier || raw.key)
  const key = identifier || (number != null ? `#${number}` : cleanString(raw.id) || 'issue')
  const id = cleanString(raw.id) || `${source}:${key}`
  return {
    id,
    key,
    number,
    title,
    body: cleanString(raw.body ?? raw.description),
    state: normalizeState(raw.state),
    labels: normalizeLabels(raw.labels),
    author: normalizeAuthor(raw.author ?? raw.user ?? raw.assignee),
    url: safeExternalUrl(raw.url || raw.html_url),
    updatedAt: cleanString(raw.updated_at || raw.updatedAt || raw.created_at || raw.createdAt),
    source,
  }
}

export function summarizeChecks(checks = []) {
  const list = Array.isArray(checks) ? checks : []
  let passing = 0
  let failing = 0
  let pending = 0
  let skipped = 0
  for (const check of list) {
    if (check?.status === 'passing') passing++
    else if (check?.status === 'failing') failing++
    else if (check?.status === 'skipped') skipped++
    else pending++
  }
  return { total: list.length, passing, failing, pending, skipped }
}

export function normalizePr(raw) {
  if (!raw || typeof raw !== 'object') return null
  const title = cleanString(raw.title)
  if (!title) return null
  const number = Number.isFinite(Number(raw.number)) && Number(raw.number) > 0 ? Math.trunc(Number(raw.number)) : null
  const key = number != null ? `#${number}` : cleanString(raw.id) || 'pr'
  const id = cleanString(raw.id) || `pr:${key}`
  const checks = Array.isArray(raw.checks)
    ? raw.checks.map((c, idx) => normalizeCheck(c, idx)).filter(Boolean)
    : []
  const comments = Array.isArray(raw.comments)
    ? raw.comments.map((c, idx) => normalizeReviewComment(c, idx)).filter(Boolean)
    : []
  return {
    id,
    key,
    number,
    title,
    body: cleanString(raw.body ?? raw.description),
    state: normalizeState(raw.state, Boolean(raw.merged || raw.merged_at)),
    draft: Boolean(raw.draft || raw.isDraft),
    branch: cleanString(raw.branch || raw.head_ref || raw.headRefName || raw.head?.ref),
    baseBranch: cleanString(raw.base_branch || raw.base_ref || raw.baseBranch || raw.baseRefName || raw.base?.ref),
    labels: normalizeLabels(raw.labels),
    author: normalizeAuthor(raw.author ?? raw.user),
    url: safeExternalUrl(raw.url || raw.html_url),
    updatedAt: cleanString(raw.updated_at || raw.updatedAt || raw.created_at || raw.createdAt),
    checks,
    comments,
    checksSummary: summarizeChecks(checks),
  }
}

export function collectLabels(items = []) {
  const map = new Map()
  for (const item of Array.isArray(items) ? items : []) {
    for (const label of item?.labels ?? []) {
      const lower = label.toLowerCase()
      if (!map.has(lower)) map.set(lower, label)
    }
  }
  return [...map.values()].sort((a, b) => a.localeCompare(b))
}

export function filterIssues(
  items = [],
  { state = 'open', label = 'all', source = 'all', query = '' } = {},
) {
  const needle = cleanString(query).toLowerCase()
  const targetLabel = cleanString(label).toLowerCase()
  return (Array.isArray(items) ? items : []).filter((item) => {
    if (!item?.id) return false
    if (state === 'open' && item.state !== 'open') return false
    if (state === 'closed' && item.state === 'open') return false
    if (source !== 'all' && item.source && item.source !== source) return false
    if (targetLabel && targetLabel !== 'all') {
      const hasLabel = (item.labels ?? []).some((entry) => entry.toLowerCase() === targetLabel)
      if (!hasLabel) return false
    }
    if (!needle) return true
    const haystack = [
      item.key,
      item.title,
      item.body,
      item.author,
      item.branch,
      item.baseBranch,
      ...(item.labels ?? []),
    ]
    return haystack.some((val) => typeof val === 'string' && val.toLowerCase().includes(needle))
  })
}

export function formatIssueChatPrompt(issue) {
  if (!issue) return ''
  const sourceLabel = issue.source === 'linear' ? 'Linear issue' : 'GitHub issue'
  const lines = [`Work on ${sourceLabel} ${issue.key}: ${issue.title}`]
  const meta = []
  if (issue.state) meta.push(`State: ${issue.state}`)
  if (issue.labels?.length) meta.push(`Labels: ${issue.labels.join(', ')}`)
  if (issue.url) meta.push(`Link: ${issue.url}`)
  if (meta.length) lines.push('', meta.join(' | '))
  if (issue.body) {
    const excerpt = issue.body.length > 1400 ? `${issue.body.slice(0, 1400).trim()}...` : issue.body
    lines.push('', 'Details:', excerpt)
  }
  lines.push(
    '',
    'Inspect the relevant code in this workspace, explain the root cause, and propose or implement a verified fix.',
  )
  return lines.join('\n')
}

export function seedIssueDraft(existingDraft, issue) {
  return carryAppDraft(existingDraft ?? '', formatIssueChatPrompt(issue))
}

export function formatFailingCheckPrompt(pr, checks = null) {
  if (!pr) return ''
  const list = Array.isArray(checks) ? checks : pr.checks ?? []
  const failing = list.filter((c) => c?.status === 'failing')
  const chosen = failing.length > 0 ? failing : list
  const lines = [`Fix failing CI checks on PR ${pr.key}: ${pr.title}`]
  const meta = []
  if (pr.branch) meta.push(`Branch: ${pr.branch}${pr.baseBranch ? ` -> ${pr.baseBranch}` : ''}`)
  if (pr.url) meta.push(`Link: ${pr.url}`)
  if (meta.length) lines.push('', meta.join(' | '))

  if (chosen.length === 0) {
    lines.push('', 'No individual check logs were reported. Inspect the branch test and build output.')
  } else {
    lines.push('', 'Failing checks:')
    for (const check of chosen) {
      const detail = check.summary ? ` - ${check.summary}` : ''
      const link = check.detailsUrl ? ` (${check.detailsUrl})` : ''
      lines.push(`- ${check.name} [${check.conclusion}]${detail}${link}`)
    }
  }
  lines.push('', 'Reproduce the failure locally, fix the cause, and re-run the affected checks.')
  return lines.join('\n')
}

export function formatReviewCommentsPrompt(pr, comments = null) {
  if (!pr) return ''
  const list = openComments(Array.isArray(comments) ? comments : pr.comments)
  const lines = [`Address review comments on PR ${pr.key}: ${pr.title}`]
  const meta = []
  if (pr.branch) meta.push(`Branch: ${pr.branch}${pr.baseBranch ? ` -> ${pr.baseBranch}` : ''}`)
  if (pr.url) meta.push(`Link: ${pr.url}`)
  if (meta.length) lines.push('', meta.join(' | '))

  if (list.length === 0) {
    lines.push('', 'No review comments were returned for this pull request.')
  } else {
    lines.push('', 'Review comments:')
    for (const comment of list) {
      const anchor = comment.path
        ? `${comment.path}${comment.line ? `:L${comment.line}` : ''}`
        : 'General'
      const since = comment.outdated ? ', the code has changed since' : ''
      lines.push(`- ${anchor} (@${comment.author}${since}): ${comment.body}`)
    }
  }
  lines.push('', 'Address each comment cleanly, keep existing tests green, and summarize what changed.')
  return lines.join('\n')
}

// gh asks for this many at most, so a longer list says it was cut.
export const ISSUE_LIMIT = 100

/**
 * Why GitHub could not be read, from the daemon's answer. The status decides
 * where it can; the rest are gh's own words. Order matters: gh ends its "not a
 * GitHub remote" line with a hint to run `gh auth login`.
 */
export function classifyGithubError(err) {
  const status = err?.status ?? err?.code
  const msg = String(err?.message ?? '').toLowerCase()
  const says = (...words) => words.some((word) => msg.includes(word))
  if (err?.body?.available === false || says('gh not found', 'gh cli is not installed', 'gh is not installed', 'not installed', 'enoent')) return 'not-installed'
  if (status === 404 || status === 405 || status === 501) return 'unsupported'
  if (says('not a git repository', 'no git remotes', 'none of the git remotes')) return 'not-github'
  if (says('has disabled issues')) return 'issues-off'
  if (says('must point to an existing directory')) return 'no-folder'
  if (says('gh auth login', 'gh auth', 'not logged in', 'not authenticated', 'bad credentials', 'http 401', 'authentication token')) return 'signed-out'
  if (says('could not resolve to a repository', 'http 404', 'http 403')) return 'no-access'
  return 'error'
}

/** gh's own sentence, when it is gh that failed and not the way to it. */
export function githubSaid(error) {
  const said = String(error?.message ?? '').match(/^GitHub CLI command failed: ([\s\S]+)$/)?.[1].trim()
  return said ? `GitHub CLI said: \u201c${said.replace(/[.\s]+$/, '')}\u201d.` : null
}

/**
 * What the page says when it has no list, and the next step. `steps` are the
 * buttons: check again, another project, or the pull requests.
 */
export function githubNotice(kind, { project, folder = '', machine = 'this computer', detail = '' }) {
  switch (kind) {
    case 'not-installed': return {
      title: `GitHub CLI is not installed on ${machine}`,
      text: 'RMA reads GitHub through it. Install it, sign in with gh auth login, then check again.',
      link: { label: 'Get GitHub CLI', url: 'https://cli.github.com' }, steps: ['check'],
    }
    case 'signed-out': return {
      title: `Not signed in to GitHub on ${machine}`,
      text: 'Run this in a terminal there, then check again.', command: 'gh auth login', steps: ['check'],
    }
    case 'not-github': return {
      title: `${project} is not a GitHub project`,
      text: 'Its folder has no GitHub remote.', steps: ['choose', 'check'],
    }
    case 'issues-off': return {
      title: `Issues are turned off for ${project}`,
      text: 'The repository still has its pull requests.', steps: ['prs', 'choose'],
    }
    case 'no-folder': return {
      title: `The folder for ${project} is missing`,
      text: `${folder} is not on ${machine}.`, steps: ['choose', 'check'],
    }
    case 'no-access': return {
      title: `GitHub did not open the repository for ${project}`,
      text: `The GitHub account signed in on ${machine} may not have access to it.`, steps: ['check', 'choose'],
    }
    case 'unsupported': return {
      title: `RMA on ${machine} cannot read GitHub yet`,
      text: 'Update RMA there, then check again.', steps: ['check', 'choose'],
    }
    case 'offline': return {
      title: 'RMA is not connected',
      text: 'The list loads when it is connected again.', steps: [],
    }
    default: return {
      title: 'Could not load from GitHub', text: detail, steps: ['check', 'choose'],
    }
  }
}

function buildQuery(params) {
  const sp = new URLSearchParams()
  for (const [k, v] of Object.entries(params)) {
    if (v != null && String(v).trim() !== '') sp.set(k, String(v).trim())
  }
  const str = sp.toString()
  return str ? `?${str}` : ''
}

/**
 * Daemon `/github/*` adapter. `cwd` is the project's folder on the machine the
 * api points at: gh finds the repository from it. A read never throws: it
 * answers `ready` with items, or the reason from `classifyGithubError`.
 */
export function createGithubClient({ api = null } = {}) {
  const canCall = () => Boolean(api?.ready && typeof api.call === 'function')
  async function read(path, field, normalize) {
    if (!canCall()) return { status: 'offline', items: [] }
    try {
      const res = await api.call('GET', path)
      if (res?.available === false) return { status: 'not-installed', items: [] }
      const rows = Array.isArray(res?.[field]) ? res[field] : []
      return { status: 'ready', items: rows.map(normalize).filter(Boolean) }
    } catch (error) {
      return { status: classifyGithubError(error), items: [], error }
    }
  }
  const pr = (number) => `/github/prs/${encodeURIComponent(number)}`

  return {
    listIssues: ({ cwd, state = 'open' }) =>
      read(`/github/issues${buildQuery({ cwd, state, limit: ISSUE_LIMIT })}`, 'issues', normalizeIssue),
    listPrs: ({ cwd, state = 'open' }) =>
      read(`/github/prs${buildQuery({ cwd, state, limit: ISSUE_LIMIT })}`, 'prs', normalizePr),

    async getPrChecks(number, { cwd }) {
      const res = await read(`${pr(number)}/checks${buildQuery({ cwd, logs: false })}`, 'checks', normalizeCheck)
      // gh fails on a pull request whose branch runs no checks.
      if (/no checks reported/i.test(res.error?.message ?? '')) return { status: 'ready', items: [] }
      return res
    },
    getPrComments: (number, { cwd }) =>
      read(`${pr(number)}/comments${buildQuery({ cwd })}`, 'comments', normalizeReviewComment),

    /** The prompt that fixes a pull request's failing checks, with their logs. */
    async getChecksPrompt(row, { cwd }) {
      try {
        const res = await api.call('POST', `${pr(row.number)}/fix-prompt`, {
          cwd, kind: 'failing_checks', include_logs: true, pr_title: row.title,
        })
        const prompt = cleanString(res?.prompt)
        if (prompt) return prompt
      } catch {
        /* The checks themselves are known, so the chat starts without logs. */
      }
      return formatFailingCheckPrompt(row)
    },
  }
}
