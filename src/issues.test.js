import assert from 'node:assert/strict'
import test from 'node:test'
import {
  classifyGithubError,
  collectLabels,
  createGithubClient,
  filterIssues,
  formatFailingCheckPrompt,
  formatIssueChatPrompt,
  formatReviewCommentsPrompt,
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

test('createGithubClient surfaces gh-missing, unmounted, and live daemon responses cleanly', async () => {
  const unmounted = createGithubClient({ api: null })
  assert.equal((await unmounted.listIssues()).status, 'unmounted')
  assert.equal((await unmounted.listPrs()).status, 'unmounted')

  const missingGhApi = {
    ready: true,
    async call() {
      throw new Error('gh CLI is not installed on PATH (ENOENT)')
    },
  }
  const missingClient = createGithubClient({ api: missingGhApi })
  assert.equal((await missingClient.listIssues()).status, 'gh-missing')
  assert.equal(classifyGithubError(new Error('not logged into any github hosts')), 'gh-missing')

  const calls = []
  const bodies = []
  const liveApi = {
    ready: true,
    async call(method, path, body) {
      calls.push(`${method} ${path}`)
      if (body) bodies.push(body)
      if (path.startsWith('/github/issues')) {
        return { available: true, issues: [{ number: 5, title: 'Live issue', state: 'open' }] }
      }
      if (path.startsWith('/github/prs/5/checks')) {
        return { available: true, checks: [{ name: 'ci', conclusion: 'failure' }] }
      }
      if (path.startsWith('/github/prs/5/comments')) {
        return { available: true, comments: [{ author: 'bob', path: 'a.js', line: 10, body: 'Rename var' }] }
      }
      if (method === 'POST' && path === '/github/prs/5/fix-prompt') {
        return { prompt: 'Daemon fix prompt for PR #5' }
      }
      return {
        available: true,
        prs: [{ number: 5, title: 'Live PR', state: 'open', head_ref: 'feat/sync', base_ref: 'main' }],
      }
    },
  }
  const live = createGithubClient({ api: liveApi })
  const issuesRes = await live.listIssues({ repo: 'org/repo' })
  assert.equal(issuesRes.status, 'ready')
  assert.equal(issuesRes.items[0].key, '#5')

  const prsRes = await live.listPrs({ repo: 'org/repo' })
  assert.equal(prsRes.status, 'ready')
  assert.equal(prsRes.items[0].branch, 'feat/sync')
  assert.equal(prsRes.items[0].baseBranch, 'main')
  const checksRes = await live.getPrChecks(5)
  assert.equal(checksRes.checks[0].status, 'failing')
  const commentsRes = await live.getPrComments(5)
  assert.equal(commentsRes.comments[0].line, 10)
  const prompt = await live.getPrFixPrompt(prsRes.items[0], { kind: 'checks' })
  assert.equal(prompt, 'Daemon fix prompt for PR #5')
  assert.ok(calls.includes('GET /github/issues?repo=org%2Frepo'))
  assert.ok(calls.includes('POST /github/prs/5/fix-prompt'))
  assert.equal(bodies[0].kind, 'failing_checks')

  // `available: false` (daemon github.rs response) maps to `gh-missing`.
  const unavailable = createGithubClient({
    api: { ready: true, async call() { return { available: false, error: 'gh missing' } } },
  })
  assert.equal((await unavailable.listIssues()).status, 'gh-missing')
  assert.equal((await unavailable.listPrs()).status, 'gh-missing')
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
