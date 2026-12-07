// GitHub & Linear Issues / PR CI Checks logic, prompt builders, and daemon
// `/github/*` client adapter with graceful `gh` missing / unmounted handling.

import { carryAppDraft } from './app-selection.js'
import { consoleError } from './error-copy.js'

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
  }
}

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
  const list = Array.isArray(comments) ? comments : pr.comments ?? []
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
      lines.push(`- ${anchor} (@${comment.author}): ${comment.body}`)
    }
  }
  lines.push('', 'Address each comment cleanly, keep existing tests green, and summarize what changed.')
  return lines.join('\n')
}

export function classifyGithubError(err) {
  const status = err?.status ?? err?.code
  if (status === 404 || status === 405 || status === 501) return 'unmounted'
  const msg = String(err?.message ?? err?.body ?? '').toLowerCase()
  if (
    msg.includes('gh not found') ||
    msg.includes('gh cli') ||
    msg.includes('gh is not installed') ||
    msg.includes('not installed') ||
    msg.includes('enoent') ||
    msg.includes('gh auth') ||
    msg.includes('not authenticated') ||
    msg.includes('not logged into any github')
  ) {
    return 'gh-missing'
  }
  if (msg.includes('404') || msg.includes('not implemented') || msg.includes('route not found')) {
    return 'unmounted'
  }
  return 'error'
}

function buildQuery(params) {
  const sp = new URLSearchParams()
  for (const [k, v] of Object.entries(params)) {
    if (v != null && String(v).trim() !== '' && v !== 'all') {
      sp.set(k, String(v).trim())
    }
  }
  const str = sp.toString()
  return str ? `?${str}` : ''
}

/**
 * Daemon `/github/*` adapter:
 * - `GET /github/issues`
 * - `GET /github/prs`
 * - `GET /github/prs/{number}/checks`
 * - `GET /github/prs/{number}/comments`
 * - `POST /github/prs/{number}/fix-prompt`
 */
export function createGithubClient({ api = null } = {}) {
  const canCall = () => Boolean(api?.ready && typeof api.call === 'function')
  const isGhUnavailable = (res) => res?.available === false || res?.gh_available === false

  return {
    async listIssues({ repo = null, state = 'all' } = {}) {
      if (!canCall()) return { status: 'unmounted', items: [] }
      try {
        const qs = buildQuery({ repo, state })
        const res = await api.call('GET', `/github/issues${qs}`)
        if (isGhUnavailable(res)) return { status: 'gh-missing', items: [] }
        const rows = Array.isArray(res?.issues) ? res.issues : Array.isArray(res) ? res : []
        return { status: 'ready', items: rows.map(normalizeIssue).filter(Boolean) }
      } catch (err) {
        const kind = classifyGithubError(err)
        if (kind === 'gh-missing' || kind === 'unmounted') return { status: kind, items: [] }
        throw err
      }
    },

    async listPrs({ repo = null, state = 'all' } = {}) {
      if (!canCall()) return { status: 'unmounted', items: [] }
      try {
        const qs = buildQuery({ repo, state })
        const res = await api.call('GET', `/github/prs${qs}`)
        if (isGhUnavailable(res)) return { status: 'gh-missing', items: [] }
        const rows = Array.isArray(res?.prs)
          ? res.prs
          : Array.isArray(res?.pull_requests)
            ? res.pull_requests
            : Array.isArray(res)
              ? res
              : []
        return { status: 'ready', items: rows.map(normalizePr).filter(Boolean) }
      } catch (err) {
        const kind = classifyGithubError(err)
        if (kind === 'gh-missing' || kind === 'unmounted') return { status: kind, items: [] }
        throw err
      }
    },

    async getPrChecks(number, { repo = null } = {}) {
      if (!number) throw consoleError('A pull request number is required to load checks.')
      if (!canCall()) return { status: 'unmounted', checks: [] }
      try {
        const qs = buildQuery({ repo })
        const res = await api.call('GET', `/github/prs/${encodeURIComponent(number)}/checks${qs}`)
        if (isGhUnavailable(res)) return { status: 'gh-missing', checks: [] }
        const rows = Array.isArray(res?.checks) ? res.checks : Array.isArray(res) ? res : []
        return {
          status: 'ready',
          checks: rows.map((c, idx) => normalizeCheck(c, idx)).filter(Boolean),
        }
      } catch (err) {
        const kind = classifyGithubError(err)
        if (kind === 'gh-missing' || kind === 'unmounted') return { status: kind, checks: [] }
        throw err
      }
    },

    async getPrComments(number, { repo = null } = {}) {
      if (!number) throw consoleError('A pull request number is required to load review comments.')
      if (!canCall()) return { status: 'unmounted', comments: [] }
      try {
        const qs = buildQuery({ repo })
        const res = await api.call('GET', `/github/prs/${encodeURIComponent(number)}/comments${qs}`)
        if (isGhUnavailable(res)) return { status: 'gh-missing', comments: [] }
        const rows = Array.isArray(res?.comments) ? res.comments : Array.isArray(res) ? res : []
        return {
          status: 'ready',
          comments: rows.map((c, idx) => normalizeReviewComment(c, idx)).filter(Boolean),
        }
      } catch (err) {
        const kind = classifyGithubError(err)
        if (kind === 'gh-missing' || kind === 'unmounted') return { status: kind, comments: [] }
        throw err
      }
    },

    async getPrFixPrompt(pr, { repo = null, kind = 'checks' } = {}) {
      if (!pr) throw consoleError('Select a pull request before building a prompt.')
      if (canCall() && pr.number != null) {
        try {
          const daemonKind =
            kind === 'comments' || kind === 'review_comments'
              ? 'review_comments'
              : kind === 'both'
                ? 'both'
                : 'failing_checks'
          const body = {
            kind: daemonKind,
            include_logs: true,
            ...(repo ? { repo } : {}),
            ...(pr.title ? { pr_title: pr.title } : {}),
          }
          const res = await api.call('POST', `/github/prs/${encodeURIComponent(pr.number)}/fix-prompt`, body)
          const prompt = cleanString(res?.prompt)
          if (prompt) return prompt
        } catch (err) {
          const classified = classifyGithubError(err)
          if (classified === 'error') throw err
        }
      }
      return kind === 'comments' || kind === 'review_comments'
        ? formatReviewCommentsPrompt(pr)
        : formatFailingCheckPrompt(pr)
    },
  }
}
