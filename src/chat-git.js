// The Git side of the Changes view, as pure rules: the words for a chat
// folder's git state, the defaults a commit or a pull request starts from,
// and a unified diff split into rows the panel draws. The panel
// (GitPanel.jsx) holds the state; everything it says comes from here, so the
// words are tested without a DOM.

import { MAX_RENDER_ROWS } from './render-budget.js'

const CHANGE_WORD = {
  added: 'added',
  modified: 'modified',
  deleted: 'deleted',
  renamed: 'renamed',
  copied: 'copied',
  untracked: 'new',
  conflicted: 'conflict',
  changed: 'changed',
}

/** The short word a changed file carries in the list. */
export function changeWord(change) {
  return CHANGE_WORD[change] ?? 'changed'
}

/** "1 file" / "3 files". */
export function fileCount(n) {
  return n === 1 ? '1 file' : `${n} files`
}

function commits(n) {
  return n === 1 ? '1 commit' : `${n} commits`
}

/**
 * One line about where the folder stands: its branch, and how it sits
 * against its upstream. Null when the folder is not in git.
 */
export function branchLine(status) {
  if (!status?.repository) return null
  const name = status.branch ?? (status.detached ? `detached at ${status.detached}` : 'no branch')
  if (!status.branch) return name
  if (!status.upstream) {
    return status.remote ? `${name} · not pushed yet` : `${name} · no remote`
  }
  const parts = []
  if (status.ahead > 0) parts.push(`${commits(status.ahead)} to push`)
  if (status.behind > 0) parts.push(`${status.behind} behind`)
  return parts.length ? `${name} · ${parts.join(', ')}` : `${name} · up to date with ${status.upstream}`
}

/** What can be done right now, and the reason when it can't. */
export function gitActions(status) {
  const out = {
    commit: { ok: false, why: null },
    push: { ok: false, why: null },
    pr: { ok: false, why: null },
  }
  if (!status?.repository) {
    const why = status?.reason ?? "This chat's folder is not in a git repository."
    for (const k of Object.keys(out)) out[k].why = why
    return out
  }
  const busy = status.busy ? 'A turn is running in this chat. Wait for it to finish, or stop it.' : null
  const changed = (status.files_total ?? status.files?.length ?? 0) > 0
  out.commit = changed
    ? { ok: !busy, why: busy }
    : { ok: false, why: 'Nothing has changed since the last commit.' }
  const onBranch = Boolean(status.branch)
  const hasRemote = Boolean(status.remote)
  const pushable = !status.upstream || status.ahead > 0
  if (!onBranch) out.push = { ok: false, why: 'The folder is not on a branch.' }
  else if (!hasRemote) out.push = { ok: false, why: 'This repository has no remote to push to.' }
  else if (!pushable) out.push = { ok: false, why: 'Everything is pushed.' }
  else out.push = { ok: true, why: null }
  // `commits` are measured against the remote's default branch (or where the
  // worktree started), never against what is pushed: right after a push the
  // pull request still has them to carry.
  if (!onBranch) out.pr = { ok: false, why: 'The folder is not on a branch.' }
  else if (!status.remote?.github) out.pr = { ok: false, why: 'Pull requests open on GitHub remotes, with this machine’s gh.' }
  else if (!(status.commits?.length > 0)) out.pr = { ok: false, why: 'The branch has no commits of its own yet.' }
  else out.pr = { ok: true, why: null }
  return out
}

/** The message a commit starts from: the chat's title, when it has one. */
export function defaultCommitMessage(chatTitle) {
  const title = String(chatTitle ?? '').trim()
  return title && title.toLowerCase() !== 'new chat' ? title : ''
}

/**
 * What a pull request starts from: the newest commit's subject as the title
 * (or the chat's), and the branch's commits as the body.
 */
export function defaultPullRequest(status, chatTitle) {
  const list = Array.isArray(status?.commits) ? status.commits : []
  const title = list[0]?.subject ?? status?.last_commit?.subject ?? defaultCommitMessage(chatTitle)
  const body = list.length > 1 ? list.map((c) => `- ${c.subject}`).join('\n') : ''
  return { title: title ?? '', body, draft: false }
}

/**
 * A unified diff as rows: a file header per file, hunk headers, and lines
 * marked add, del or ctx. At most MAX_RENDER_ROWS rows; `cut` says how
 * many more there were.
 */
export function diffRows(text) {
  const rows = []
  let cut = 0
  const push = (row) => {
    if (rows.length < MAX_RENDER_ROWS) rows.push(row)
    else cut += 1
  }
  // A file's header runs from `diff --git` to its first hunk. Only there are
  // `---`/`+++` lines headers: inside a hunk they are a removed line that
  // began with `--` or an added one that began with `++`.
  let inHeader = false
  for (const line of String(text ?? '').split('\n')) {
    if (line.startsWith('diff --git ')) {
      inHeader = true
      const m = / b\/(.+)$/.exec(line)
      push({ kind: 'file', text: m ? m[1] : line.slice(11) })
    } else if (line.startsWith('@@')) {
      inHeader = false
      push({ kind: 'hunk', text: line })
    } else if (
      inHeader &&
      (line.startsWith('index ') ||
      line.startsWith('--- ') ||
      line.startsWith('+++ ') ||
      line.startsWith('new file mode') ||
      line.startsWith('deleted file mode') ||
      line.startsWith('similarity index') ||
      line.startsWith('rename from') ||
      line.startsWith('rename to') ||
      line.startsWith('old mode') ||
      line.startsWith('new mode'))
    ) {
      continue
    } else if (inHeader && line.startsWith('Binary files')) {
      push({ kind: 'meta', text: 'Binary file' })
    } else if (line.startsWith('+')) {
      push({ kind: 'add', text: line.slice(1) })
    } else if (line.startsWith('-')) {
      push({ kind: 'del', text: line.slice(1) })
    } else if (line.startsWith(' ')) {
      push({ kind: 'ctx', text: line.slice(1) })
    } else if (line.startsWith('\\')) {
      push({ kind: 'meta', text: line.slice(2) })
    }
  }
  return { rows, cut }
}
