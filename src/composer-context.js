// What the + menu can bring into a message from the work itself: an issue, a
// pull request, or the changes not committed yet. Each becomes a document
// attachment, so it shows as a chip that can be read and removed before the
// message goes. Pure: tested without a DOM.

import { createGithubClient, githubNotice, githubSaid, openComments } from './issues.js'
import { MAX_DOCUMENT_CHARS } from './document-limits.js'

// Room for the line that says the rest was left out.
const MAX_TEXT = MAX_DOCUMENT_CHARS - 200

const folderName = (folder) => String(folder ?? '').split(/[\\/]/).filter(Boolean).pop() ?? 'This folder'

/** `text` within what one attachment holds, cut at a line, saying so. */
export function fitted(text, { cut = false, rest = 'The rest was left out.' } = {}) {
  if (text.length <= MAX_TEXT) return cut ? `${text}\n\n${rest}` : text
  const end = text.lastIndexOf('\n', MAX_TEXT)
  return `${text.slice(0, end > 0 ? end : MAX_TEXT)}\n\n${rest}`
}

const attachment = (name, format, text) => ({ kind: 'document', name, format, text })

function heading(item, kind) {
  return [
    `${kind} ${item.key}: ${item.title}`,
    item.url,
    [
      `State: ${item.draft ? 'draft' : item.state}`,
      item.author && `Author: ${item.author}`,
      item.branch && `Branch: ${item.branch}${item.baseBranch ? ` into ${item.baseBranch}` : ''}`,
      item.labels?.length && `Labels: ${item.labels.join(', ')}`,
    ].filter(Boolean).join('\n'),
  ].filter(Boolean).join('\n')
}

export function issueDocument(issue) {
  return attachment(`${issue.key} ${issue.title}`, 'Issue', fitted([heading(issue, 'Issue'), issue.body].filter(Boolean).join('\n\n')))
}

/** `checks` and `comments` are the client's answers: one that failed says so. */
export function pullDocument(pull, checks, comments) {
  const failing = checks.items.filter((check) => check.status === 'failing')
  const open = openComments(comments.items)
  const parts = [heading(pull, 'Pull request'), pull.body]
  if (checks.status !== 'ready') parts.push('Its checks could not be read.')
  else if (failing.length) {
    parts.push(['Failing checks:', ...failing.map((check) => `- ${check.name}${check.detailsUrl ? ` (${check.detailsUrl})` : ''}`)].join('\n'))
  }
  if (comments.status !== 'ready') parts.push('Its review comments could not be read.')
  else if (open.length) {
    parts.push(['Open review comments:', ...open.map((comment) => {
      const at = comment.path ? `${comment.path}${comment.line ? `:${comment.line}` : ''}` : 'General'
      return `- ${at} (${comment.author}${comment.outdated ? ', the code has changed since' : ''}): ${comment.body}`
    })].join('\n'))
  }
  return attachment(`${pull.key} ${pull.title}`, 'Pull request', fitted(parts.filter(Boolean).join('\n\n')))
}

export function changesDocument(answer, folder) {
  const diff = answer?.diff ?? ''
  if (!diff.trim()) throw new Error('There are no uncommitted changes here now.')
  return attachment('Uncommitted changes', 'Diff', fitted(
    `Uncommitted changes in ${folder}, against the last commit:\n\n${diff}`,
    { cut: answer.truncated === true, rest: 'The rest of the diff was left out because it is too long. Run git diff to read it.' },
  ))
}

const when = (item) => Date.parse(item.updatedAt) || 0

/** Open issues and pull requests in one list, the latest first. */
export function workRows(issues, pulls) {
  return [...issues.map((item) => ({ item, pull: false })), ...pulls.map((item) => ({ item, pull: true }))]
    .sort((a, b) => when(b.item) - when(a.item))
    .map(({ item, pull }) => ({
      id: `${pull ? 'pull' : 'issue'}:${item.id}`, name: item.title, hint: item.key, searchText: item.key,
      icon: pull ? 'pull' : 'issue', veiled: true, item, pull,
    }))
}

/**
 * A project's open issues and pull requests: `{ rows }`, or `{ problem }` with
 * the sentence that says why there are none to show. A repository with its
 * issues turned off still has its pull requests.
 */
export async function readWork({ api, folder, machine }) {
  const client = createGithubClient({ api })
  const [issues, pulls] = await Promise.all([client.listIssues({ cwd: folder }), client.listPrs({ cwd: folder })])
  if (issues.status === 'ready' || pulls.status === 'ready') return { rows: workRows(issues.items, pulls.items) }
  const failed = issues.status === 'issues-off' ? pulls : issues
  const notice = githubNotice(failed.status, {
    project: folderName(folder), folder, machine, detail: githubSaid(failed.error) ?? 'Try again in a moment.',
  })
  return { problem: `${notice.title}. ${notice.command ? `Run ${notice.command} in a terminal there, then try again.` : notice.text}` }
}

/** The attachment for one row of `workRows`. */
export async function readWorkItem({ item, pull }, { api, folder }) {
  if (!pull) return issueDocument(item)
  const client = createGithubClient({ api })
  const [checks, comments] = await Promise.all([
    client.getPrChecks(item.number, { cwd: folder }), client.getPrComments(item.number, { cwd: folder }),
  ])
  return pullDocument(item, checks, comments)
}

/** What the changes row says at its end, from the count or its failure. */
export function changesHint(count) {
  if (count == null) return { hint: null, disabled: false }
  if (count === 'old') return { hint: 'Update RMA there', disabled: true }
  if (count === 'failed') return { hint: null, disabled: false }
  if (count === 0) return { hint: 'None', disabled: true }
  return { hint: `${count} ${count === 1 ? 'file' : 'files'}`, disabled: false }
}
