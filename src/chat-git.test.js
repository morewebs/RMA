import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import {
  branchLine,
  changeWord,
  defaultCommitMessage,
  defaultPullRequest,
  diffRows,
  fileCount,
  gitActions,
} from './chat-git.js'
import { MAX_RENDER_ROWS } from './render-budget.js'

const repo = (over = {}) => ({
  repository: true,
  branch: 'rma/chat-1a2b3c4d',
  upstream: null,
  ahead: 0,
  behind: 0,
  files: [],
  files_total: 0,
  remote: { name: 'origin', url: 'https://github.com/o/r.git', github: true },
  commits: [],
  busy: false,
  ...over,
})

test('the branch line says where the folder stands against its upstream', () => {
  assert.equal(branchLine(null), null)
  assert.equal(branchLine({ repository: false }), null)
  assert.equal(branchLine(repo()), 'rma/chat-1a2b3c4d · not pushed yet')
  assert.equal(branchLine(repo({ remote: null })), 'rma/chat-1a2b3c4d · no remote')
  assert.equal(branchLine(repo({ upstream: 'origin/x', ahead: 2, behind: 1 })), 'rma/chat-1a2b3c4d · 2 commits to push, 1 behind')
  assert.equal(branchLine(repo({ upstream: 'origin/x' })), 'rma/chat-1a2b3c4d · up to date with origin/x')
  assert.equal(branchLine(repo({ branch: null, detached: 'abc1234' })), 'detached at abc1234')
})

test('commit needs changes and no running turn; push needs a branch and a remote; a PR needs GitHub', () => {
  let a = gitActions(repo())
  assert.equal(a.commit.ok, false)
  assert.match(a.commit.why, /Nothing has changed/)
  assert.equal(a.push.ok, true)
  a = gitActions(repo({ files_total: 2, busy: true }))
  assert.equal(a.commit.ok, false)
  assert.match(a.commit.why, /turn is running/)
  a = gitActions(repo({ files_total: 2 }))
  assert.equal(a.commit.ok, true)
  a = gitActions(repo({ upstream: 'origin/x', ahead: 0, commits: [] }))
  assert.equal(a.push.ok, false)
  assert.match(a.push.why, /Everything is pushed/)
  assert.equal(a.pr.ok, false)
  // Right after a push nothing is ahead, and the pull request is still there to open.
  a = gitActions(repo({ upstream: 'origin/x', ahead: 0, commits: [{ sha: 'a', subject: 'Work' }] }))
  assert.equal(a.pr.ok, true)
  a = gitActions(repo({ remote: { name: 'origin', url: 'https://gitlab.com/o/r', github: false } }))
  assert.equal(a.pr.ok, false)
  assert.match(a.pr.why, /GitHub/)
  a = gitActions({ repository: false, reason: 'not in git' })
  assert.equal(a.commit.why, 'not in git')
  assert.equal(a.pr.ok, false)
})

test('a commit starts from the chat title and a pull request from the branch commits', () => {
  assert.equal(defaultCommitMessage('Fix the login form'), 'Fix the login form')
  assert.equal(defaultCommitMessage('New chat'), '')
  assert.equal(defaultCommitMessage(null), '')
  const pr = defaultPullRequest(repo({ commits: [{ sha: 'b', subject: 'Second' }, { sha: 'a', subject: 'First' }] }), 'T')
  assert.deepEqual(pr, { title: 'Second', body: '- Second\n- First', draft: false })
  assert.equal(defaultPullRequest(repo(), 'Chat title').title, 'Chat title')
})

test('a unified diff becomes file, hunk and line rows and stops at the render budget', () => {
  const text = [
    'diff --git a/src/a.txt b/src/a.txt',
    'index 1..2 100644',
    '--- a/src/a.txt',
    '+++ b/src/a.txt',
    '@@ -1 +1 @@',
    '-one',
    '+two',
    ' same',
    'diff --git a/new.txt b/new.txt',
    'new file mode 100644',
    'Binary files /dev/null and b/new.txt differ',
  ].join('\n')
  const { rows, cut } = diffRows(text)
  assert.equal(cut, 0)
  assert.deepEqual(rows.map((r) => r.kind), ['file', 'hunk', 'del', 'add', 'ctx', 'file', 'meta'])
  assert.equal(rows[0].text, 'src/a.txt')
  assert.equal(rows[2].text, 'one')
  const long = Array.from({ length: MAX_RENDER_ROWS + 9 }, () => '+x').join('\n')
  assert.equal(diffRows(long).rows.length, MAX_RENDER_ROWS)
  assert.equal(diffRows(long).cut, 9)
})

test('lines that start with -- or ++ inside a hunk are content, not headers', () => {
  const text = [
    'diff --git a/q.sql b/q.sql',
    '--- a/q.sql',
    '+++ b/q.sql',
    '@@ -1,2 +1,2 @@',
    '--- old comment',
    '+++ new comment',
    ' select 1;',
  ].join('\n')
  const { rows } = diffRows(text)
  assert.deepEqual(rows.map((r) => [r.kind, r.text]), [
    ['file', 'q.sql'],
    ['hunk', '@@ -1,2 +1,2 @@'],
    ['del', '-- old comment'],
    ['add', '++ new comment'],
    ['ctx', 'select 1;'],
  ])
})

test('removing a worktree with ignored files asks a second time, naming them', () => {
  const panel = readFileSync(new URL('./GitPanel.jsx', import.meta.url), 'utf8')
  assert.match(panel, /err\?\.code === 'ignored-files'/)
  assert.match(panel, /removeWorktree\(true\)/)
  const api = readFileSync(new URL('./api/daemon.js', import.meta.url), 'utf8')
  assert.match(api, /discardIgnored \? \{ discard_ignored: true \} : \{\}/)
})

test('New chat forgets the last folder\'s git answer before asking about the next', () => {
  const src = readFileSync(new URL('./NewChat.jsx', import.meta.url), 'utf8')
  const effect = src.slice(src.indexOf('a quick send would ask for a worktree'))
  assert.ok(effect.indexOf('setInGit(false)') < effect.indexOf('gitPlaces'))
})

test('words for files', () => {
  assert.equal(changeWord('untracked'), 'new')
  assert.equal(changeWord('nonsense'), 'changed')
  assert.equal(fileCount(1), '1 file')
  assert.equal(fileCount(3), '3 files')
})

test('the Changes view has a Git side that reads git where the chat runs', () => {
  const modal = readFileSync(new URL('./ChangesModal.jsx', import.meta.url), 'utf8')
  assert.match(modal, /\{side === 'git' && <GitPanel chat=\{chat\} api=\{gitApi\} \/>\}/)
  // A remote machine's client is made once per machine, not per render, so
  // the panel does not reload in a loop.
  assert.match(modal, /const gitApi = useMemo\(/)
  assert.match(modal, /\[apiFor, gitDevice\]/)
  const panel = readFileSync(new URL('./GitPanel.jsx', import.meta.url), 'utf8')
  for (const call of ['chatGit(', 'chatGitDiff(', 'chatGitCommit(', 'chatGitPush(', 'chatGitPullRequest(', 'chatGitRemoveWorktree(']) {
    assert.ok(panel.includes(call), call)
  }
  // The result slot is always drawn, so a note never moves what is above it.
  assert.match(panel, /<div className="gp-note" role="status"/)
  assert.doesNotMatch(panel, /\{note && <div className="gp-note"/)
})

test('the daemon client sends the git routes to the chat', () => {
  const src = readFileSync(new URL('./api/daemon.js', import.meta.url), 'utf8')
  for (const route of ['/git`', '/git/diff`', '/git/commit`', '/git/push`', '/git/pr`', '/git/worktree/remove`']) {
    assert.ok(src.includes(`/sessions/\${seg(id)}${route}`), route)
  }
  assert.match(src, /worktree && workspace \? \{ worktree: true \}/)
})

test('no em dashes in the new console files', () => {
  for (const f of ['./chat-git.js', './GitPanel.jsx', './git-panel.css', './worktree-choice.js']) {
    assert.doesNotMatch(readFileSync(new URL(f, import.meta.url), 'utf8'), /\u2014/, f)
  }
})
