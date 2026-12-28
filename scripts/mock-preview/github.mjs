// What the GitHub CLI would say for each sample project. No network is used:
// a project is one folder, and its folder decides the answer.

const day = 86_400_000
const when = (days) => new Date(Date.now() - days * day).toISOString()
const issue = (number, title, body, labels, extra = {}) => ({
  number, title, body, state: 'OPEN', labels, author: 'sam-example',
  url: `https://github.com/example/rma/issues/${number}`, updated_at: when(number % 9), ...extra,
})
const pull = (number, title, branch, extra = {}) => ({
  number, title, body: '', state: 'OPEN', draft: false, head_ref: branch, base_ref: 'main', labels: [], author: 'jo-example',
  url: `https://github.com/example/rma/pull/${number}`, updated_at: when(number % 5), ...extra,
})

const ISSUES = [
  issue(142, 'The chat list jumps when a reply arrives', 'Scroll up in a long list and wait for a reply. The rows move under the pointer.', ['bug', 'sidebar']),
  issue(139, 'Remember the last folder in the file picker', 'It opens in the home folder every time.', ['enhancement']),
  issue(131, 'Explain what a machine is on first use', 'New people do not know why they need one.', ['docs']),
  issue(118, 'Dark menu on a light desktop', 'Fixed in the last release.', ['bug'], { state: 'CLOSED' }),
]
const PULLS = [
  pull(144, 'Hold the chat list still while replies arrive', 'fix/list-anchor'),
  pull(143, 'Update the shortcuts guide', 'docs/shortcuts'),
  pull(120, 'Follow the desktop theme in menus', 'fix/menu-theme', { state: 'MERGED' }),
]
const CHECKS = {
  144: [
    { name: 'Linux checks', state: 'FAILURE', bucket: 'fail', link: 'https://github.com/example/rma/actions/runs/1' },
    { name: 'Windows checks', state: 'SUCCESS', bucket: 'pass', link: 'https://github.com/example/rma/actions/runs/2' },
  ],
}
const COMMENTS = {
  144: [{ id: 1, author: 'ria-example', path: 'src/Sidebar.jsx', line: 88, body: 'Measure before the rows change, not after.' }],
}

const failed = (said) => ({ status: 502, body: { available: true, error: `GitHub CLI command failed: ${said}` } })
const REFUSALS = {
  '/preview/not-github': failed('no git remotes found'),
  '/preview/signed-out': failed('To get started with GitHub CLI, please run:  gh auth login'),
  '/preview/no-gh': { status: 503, body: { available: false, error: 'GitHub CLI (`gh`) is not installed or not on PATH' } },
  '/preview/unreachable': failed('error connecting to api.github.com'),
}

/** The projects of the `issues` scenario: one for each thing the page can say. */
export const GITHUB_PROJECTS = [
  ['rma', '/preview/rma'], ['quiet', '/preview/quiet'], ['not-github', '/preview/not-github'], ['signed-out', '/preview/signed-out'],
  ['no-gh', '/preview/no-gh'], ['unreachable', '/preview/unreachable'], ['slow', '/preview/slow'],
].map(([id, folder]) => ({ id, name: id, folders: [folder] }))

const DIFF = `diff --git a/src/Sidebar.jsx b/src/Sidebar.jsx
index 3f1c2aa..9b04e71 100644
--- a/src/Sidebar.jsx
+++ b/src/Sidebar.jsx
@@ -86,3 +86,4 @@
   const list = useRef(null)
-  useEffect(() => keepPlace(list.current))
+  // Measure before the rows change, not after.
+  useLayoutEffect(() => keepPlace(list.current))
`

/** The answer to a `/git/*` request about a project folder, or null for any other path. */
export function gitAnswer(method, path, query, body = {}) {
  const inGit = (folder) => ['/preview/rma', '/preview/quiet', '/preview/not-github', '/preview/signed-out', '/preview/slow'].includes(folder)
  if (path === '/git/places' && method === 'POST') {
    return { status: 200, body: { places: Object.fromEntries((body.paths ?? []).map((folder) => [folder,
      inGit(folder) ? { branch: 'main', detached: null, worktree: false, root: folder, main: folder } : null])) } }
  }
  if (path !== '/git/diff' || method !== 'GET') return null
  const cwd = query.get('cwd')
  if (!inGit(cwd)) return { status: 409, body: { error: 'this folder is not in a git repository' } }
  const own = cwd === '/preview/rma'
  return { status: 200, body: query.get('stat') === 'true' ? { files: own ? 1 : 0 } : { diff: own ? DIFF : '', truncated: false } }
}

/** The answer to a `/github/*` request, or null for any other path. */
export async function githubAnswer(method, path, query, body = {}) {
  if (!path.startsWith('/github/')) return null
  const cwd = query.get('cwd') ?? body.cwd
  // gh reads the repository from the folder it runs in, so one must be named.
  if (!cwd) return failed('not a git repository (or any of the parent directories): .git')
  if (REFUSALS[cwd]) return REFUSALS[cwd]
  if (cwd === '/preview/slow') await new Promise((resolve) => { setTimeout(resolve, 4000) })
  const own = cwd === '/preview/rma'
  const state = query.get('state') ?? 'open'
  const only = (rows) => (own ? rows : []).filter((row) => state === 'all' || (row.state === 'OPEN') === (state === 'open'))
  const ok = (answer) => ({ status: 200, body: { available: true, ...answer } })
  if (path === '/github/issues') return ok({ issues: only(ISSUES) })
  if (path === '/github/prs') return ok({ prs: only(PULLS) })
  const [, number, part] = path.match(/^\/github\/prs\/(\d+)\/(checks|comments|fix-prompt)$/) ?? []
  if (part === 'checks') return CHECKS[number] ? ok({ checks: CHECKS[number] }) : failed("no checks reported on the 'docs/shortcuts' branch")
  if (part === 'comments') return ok({ comments: COMMENTS[number] ?? [] })
  if (part === 'fix-prompt' && method === 'POST') {
    return ok({ prompt: `Fix failing CI checks on PR #${number}: ${body.pr_title}\n\nLinux checks failed:\nExpected the first row at 120, found 164.` })
  }
  return null
}
