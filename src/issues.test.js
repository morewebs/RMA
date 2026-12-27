import assert from 'node:assert/strict'
import test from 'node:test'
import {
  ISSUE_LIMIT,
  classifyGithubError,
  collectLabels,
  createGithubClient,
  filterIssues,
  formatFailingCheckPrompt,
  formatIssueChatPrompt,
  formatReviewCommentsPrompt,
  githubNotice,
  githubSaid,
  normalizeCheck,
  normalizeIssue,
  normalizePr,
  normalizeReviewComment,
  safeExternalUrl,
  seedIssueDraft,
} from './issues.js'

test('normalizeIssue handles GitHub and Linear shapes', () => {
  const gh = normalizeIssue({
    number: 42,
    title: 'Fix flaky reconnect',
    body: 'Reconnect drops after sleep.',
    state: 'OPEN',
    labels: [{ name: 'bug' }, { name: 'Bug' }, 'network'],
    author: { login: 'octocat' },
  })
  assert.equal(gh.key, '#42')
  assert.equal(gh.source, 'github')
  assert.equal(gh.state, 'open')
  assert.deepEqual(gh.labels, ['bug', 'network'])
  assert.equal(gh.author, 'octocat')

  const lin = normalizeIssue({
    source: 'linear',
    identifier: 'ENG-108',
    title: 'Add quota reset timer',
    description: 'Surface reset countdown per App account.',
    state: 'Completed',
    labels: ['ui'],
  })
  assert.equal(lin.key, 'ENG-108')
  assert.equal(lin.source, 'linear')
  assert.equal(lin.state, 'closed')
})

test('filterIssues filters by state, label, source, and query and collectLabels deduplicates', () => {
  const items = [
    normalizeIssue({ number: 1, title: 'Login bug', state: 'open', labels: ['bug', 'auth'] }),
    normalizeIssue({ number: 2, title: 'Closed docs', state: 'closed', labels: ['docs'] }),
    normalizeIssue({ source: 'linear', identifier: 'ENG-9', title: 'Auth polish', state: 'open', labels: ['Auth'] }),
  ]

  assert.deepEqual(collectLabels(items), ['auth', 'bug', 'docs'])
  assert.equal(filterIssues(items, { state: 'open' }).length, 2)
  assert.equal(filterIssues(items, { state: 'closed' }).length, 1)
  assert.equal(filterIssues(items, { state: 'all', label: 'AUTH' }).length, 2)
  assert.equal(filterIssues(items, { state: 'all', source: 'linear' }).length, 1)
  assert.equal(filterIssues(items, { state: 'all', query: 'ENG-9' }).length, 1)
})

test('prompt formatters produce actionable prompts with zero em dashes and preserve drafts', () => {
  const issue = normalizeIssue({
    number: 77,
    title: 'Handle missing gh CLI gracefully',
    body: 'Show install guidance instead of an unhandled error.',
    labels: ['ux'],
    url: 'https://github.com/org/repo/issues/77',
  })
  const issuePrompt = formatIssueChatPrompt(issue)
  assert.match(issuePrompt, /GitHub issue #77: Handle missing gh CLI gracefully/)
  assert.match(issuePrompt, /Labels: ux/)
  assert.doesNotMatch(issuePrompt, /\u2014/)

  const combined = seedIssueDraft('Existing note', issue)
  assert.ok(combined.startsWith('Existing note\n\nWork on GitHub issue #77:'))

  const pr = normalizePr({
    number: 19,
    title: 'Refactor ACP loader',
    branch: 'feat/acp',
    baseBranch: 'main',
    checks: [
      { name: 'cargo test', conclusion: 'failure', summary: 'test_rejects_reserved_id failed' },
      { name: 'lint', conclusion: 'success' },
    ],
    comments: [
      { author: 'alice', path: 'src/acp.rs', line: 84, body: 'Reject relative command paths.' },
    ],
  })
  assert.equal(pr.checksSummary.failing, 1)
  assert.equal(pr.checksSummary.passing, 1)

  const checkPrompt = formatFailingCheckPrompt(pr)
  assert.match(checkPrompt, /PR #19: Refactor ACP loader/)
  assert.match(checkPrompt, /cargo test \[failure\]/)
  assert.doesNotMatch(checkPrompt, /lint \[success\]/)
  assert.doesNotMatch(checkPrompt, /\u2014/)

  const reviewPrompt = formatReviewCommentsPrompt(pr)
  assert.match(reviewPrompt, /src\/acp\.rs:L84 \(@alice\): Reject relative command paths\./)
  assert.doesNotMatch(reviewPrompt, /\u2014/)
})

test('a resolved review thread is not asked for again, and an outdated one says so', () => {
  const pr = normalizePr({
    number: 20,
    title: 'Threads',
    comments: [
      { author: 'alice', path: 'a.js', line: 1, body: 'Done already.', resolved: true },
      { author: 'bob', path: 'b.js', line: 2, body: 'Still open.', outdated: true },
    ],
  })
  const prompt = formatReviewCommentsPrompt(pr)
  assert.doesNotMatch(prompt, /Done already/)
  assert.match(prompt, /b\.js:L2 \(@bob, the code has changed since\): Still open\./)
  assert.match(formatReviewCommentsPrompt(pr, [pr.comments[0]]), /No review comments were returned/)
})

const answering = (answer) => {
  const calls = []
  return {
    calls,
    client: createGithubClient({ api: { ready: true, async call(method, path, body) {
      calls.push([method, path, body])
      return answer(method, path, body)
    } } }),
  }
}
const refusing = (status, message, body = null) => answering(() => {
  throw Object.assign(new Error(message), { status, body })
}).client

test('every read names the project folder, the state and the limit', async () => {
  const { calls, client } = answering((method, path) => {
    if (path.startsWith('/github/issues')) return { issues: [{ number: 5, title: 'Live issue', state: 'open' }] }
    if (path.includes('/checks')) return { checks: [{ name: 'ci', conclusion: 'failure' }] }
    if (path.includes('/comments')) return { comments: [{ author: 'bob', path: 'a.js', line: 10, body: 'Rename var' }] }
    if (method === 'POST') return { prompt: 'Fix prompt with logs' }
    return { prs: [{ number: 5, title: 'Live PR', state: 'open', head_ref: 'feat/sync', base_ref: 'main' }] }
  })
  const cwd = 'C:\\work\\calendar app'
  assert.equal((await client.listIssues({ cwd, state: 'all' })).items[0].key, '#5')
  const pr = (await client.listPrs({ cwd, state: 'closed' })).items[0]
  assert.equal(pr.branch, 'feat/sync')
  assert.equal((await client.getPrChecks(5, { cwd })).items[0].status, 'failing')
  assert.equal((await client.getPrComments(5, { cwd })).items[0].line, 10)
  assert.equal(await client.getChecksPrompt(pr, { cwd }), 'Fix prompt with logs')

  const query = (at) => new URLSearchParams(calls[at][1].split('?')[1])
  for (const at of [0, 1, 2, 3]) assert.equal(query(at).get('cwd'), cwd)
  assert.equal(query(0).get('state'), 'all', 'All asks for closed issues too')
  assert.equal(query(1).get('state'), 'closed')
  assert.equal(query(0).get('limit'), String(ISSUE_LIMIT))
  assert.deepEqual(calls[4][2], { cwd, kind: 'failing_checks', include_logs: true, pr_title: 'Live PR' })
})

test('each reason for having no list is told apart', async () => {
  const cwd = '/work/calendar'
  const reasons = [
    [503, 'GitHub CLI (gh) was not found', { available: false }, 'not-installed'],
    [502, 'gh failed: To get started with GitHub CLI, please run:  gh auth login', null, 'signed-out'],
    [502, 'gh failed: HTTP 401: Bad credentials (https://api.github.com/graphql)', null, 'signed-out'],
    [502, 'gh failed: not a git repository (or any of the parent directories): .git', null, 'not-github'],
    [502, 'gh failed: no git remotes found', null, 'not-github'],
    [502, 'gh failed: none of the git remotes configured for this repository point to a known GitHub host. To tell gh about a new GitHub host, please use `gh auth login`', null, 'not-github'],
    [502, "gh failed: the 'org/repo' repository has disabled issues", null, 'issues-off'],
    [400, 'cwd must point to an existing directory', null, 'no-folder'],
    [502, "gh failed: Could not resolve to a Repository with the name 'org/repo'.", null, 'no-access'],
    [502, 'gh failed: HTTP 404: Not Found', null, 'no-access'],
    [404, 'HTTP 404', null, 'unsupported'],
    [502, 'gh failed: HTTP 500', null, 'error'],
  ]
  for (const [status, message, body, kind] of reasons) {
    const res = await refusing(status, message, body).listIssues({ cwd })
    assert.equal(res.status, kind, message)
    assert.deepEqual(res.items, [])
    const notice = githubNotice(kind, { project: 'calendar', folder: cwd, detail: 'It said no.' })
    assert.ok(notice.title && notice.text, kind)
    assert.ok(notice.steps.length || notice.link, `${kind} has a next step`)
    assert.doesNotMatch(JSON.stringify(notice), /\u2014/)
  }
  assert.equal((await createGithubClient({ api: null }).listPrs({ cwd })).status, 'offline')
  assert.equal(classifyGithubError(null), 'error')
  assert.equal(githubSaid(new Error('GitHub CLI command failed: error connecting to api.github.com')), 'GitHub CLI said: \u201cerror connecting to api.github.com\u201d.')
  assert.equal(githubSaid(new Error('timed out')), null)
})

test('a pull request without checks has none, and a missing log does not stop the chat', async () => {
  const none = await refusing(502, "gh failed: no checks reported on the 'main' branch").getPrChecks(5, { cwd: '/a' })
  assert.deepEqual(none, { status: 'ready', items: [] })
  const pr = normalizePr({ number: 5, title: 'Live PR', checks: [{ name: 'ci', conclusion: 'failure' }] })
  assert.match(await refusing(504, 'timed out').getChecksPrompt(pr, { cwd: '/a' }), /ci \[failure\]/)
})

test('safeExternalUrl and normalizers reject javascript:, data:, file:, and malformed URLs', () => {
  assert.equal(safeExternalUrl('https://github.com/org/repo/issues/1'), 'https://github.com/org/repo/issues/1')
  assert.equal(safeExternalUrl('http://localhost:8080/check/1'), 'http://localhost:8080/check/1')
  assert.equal(safeExternalUrl('javascript:alert(1)'), '')
  assert.equal(safeExternalUrl('JAVASCRIPT:alert(1)'), '')
  assert.equal(safeExternalUrl('data:text/html,<script>alert(1)</script>'), '')
  assert.equal(safeExternalUrl('file:///etc/passwd'), '')
  assert.equal(safeExternalUrl('not a url'), '')

  const badIssue = normalizeIssue({
    number: 99,
    title: 'XSS link check',
    html_url: 'javascript:alert(1)',
  })
  assert.equal(badIssue.url, '')

  const badPr = normalizePr({
    number: 100,
    title: 'PR with bad links',
    url: 'data:text/html,evil',
    checks: [{ name: 'ci', conclusion: 'failure', details_url: 'file:///C:/Windows/win.ini' }],
    comments: [{ author: 'mallory', body: 'hi', html_url: 'javascript:void(0)' }],
  })
  assert.equal(badPr.url, '')
  assert.equal(badPr.checks[0].detailsUrl, '')
  assert.equal(badPr.comments[0].url, '')

  assert.equal(
    normalizeCheck({ name: 'ok', details_url: 'https://ci.example.com/run/42' }).detailsUrl,
    'https://ci.example.com/run/42',
  )
  assert.equal(
    normalizeReviewComment({ body: 'LGTM', url: 'https://github.com/org/repo/pull/1#r1' }).url,
    'https://github.com/org/repo/pull/1#r1',
  )
})
