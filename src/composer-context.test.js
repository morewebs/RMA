import test from 'node:test'
import assert from 'node:assert/strict'
import { changesDocument, changesHint, fitted, issueDocument, pullDocument, readWork, workRows } from './composer-context.js'
import { chatInsertion, knownChats, mentionedChats } from './composer-menus.js'
import { MAX_DOCUMENT_CHARS } from './document-limits.js'
import { normalizeCheck, normalizeIssue, normalizePr, normalizeReviewComment } from './issues.js'

const issue = normalizeIssue({ number: 5, title: 'It jumps', body: 'Scroll up.', state: 'OPEN', labels: ['bug'], url: 'https://github.com/a/b/issues/5', updated_at: '2026-12-01T00:00:00Z' })
const pull = normalizePr({ number: 7, title: 'Hold still', state: 'OPEN', head_ref: 'fix/still', base_ref: 'main', updated_at: '2026-12-02T00:00:00Z' })
const ready = (items) => ({ status: 'ready', items })

test('an issue goes in with what it says and where it is', () => {
  const doc = issueDocument(issue)
  assert.equal(doc.kind, 'document')
  assert.equal(doc.name, '#5 It jumps')
  for (const part of ['Issue #5: It jumps', 'https://github.com/a/b/issues/5', 'Labels: bug', 'Scroll up.']) assert.ok(doc.text.includes(part), part)
})

test('a pull request brings what is still open on it, and says what could not be read', () => {
  const checks = ready([{ name: 'Linux', state: 'FAILURE' }, { name: 'Windows', state: 'SUCCESS' }].map(normalizeCheck))
  const comments = ready([{ body: 'Measure first', path: 'src/a.js', line: 8, author: 'ria' }, { body: 'Settled', resolved: true }].map(normalizeReviewComment))
  const { text } = pullDocument(pull, checks, comments)
  assert.match(text, /Branch: fix\/still into main/)
  assert.match(text, /Failing checks:\n- Linux/)
  assert.doesNotMatch(text, /Windows|Settled/)
  assert.match(text, /src\/a\.js:8 \(ria\): Measure first/)
  const failed = { status: 'error', items: [] }
  assert.match(pullDocument(pull, failed, failed).text, /checks could not be read[\s\S]*comments could not be read/)
})

test('a diff too long for one attachment is cut and says so, and no diff is not an attachment', () => {
  const line = '+some words on a line\n'
  const { text } = changesDocument({ diff: line.repeat(20_000) }, '/work')
  assert.ok(text.length <= MAX_DOCUMENT_CHARS)
  assert.match(text, /left out because it is too long/)
  assert.match(changesDocument({ diff: line, truncated: true }, '/work').text, /left out because it is too long/)
  assert.doesNotMatch(changesDocument({ diff: line, truncated: false }, '/work').text, /left out/)
  assert.throws(() => changesDocument({ diff: '' }, '/work'), /no uncommitted changes/)
  assert.equal(fitted('short'), 'short')
})

test('issues and pull requests share one list, the latest first', () => {
  assert.deepEqual(workRows([issue], [pull]).map((row) => [row.hint, row.icon]), [['#7', 'pull'], ['#5', 'issue']])
})

test('a repository with its issues turned off still lists its pull requests', async () => {
  const api = { ready: true, call: async (_method, path) => {
    if (path.startsWith('/github/issues')) throw Object.assign(new Error('GitHub CLI command failed: the repository has disabled issues'), { status: 502 })
    return { prs: [{ number: 7, title: 'Hold still', state: 'OPEN' }] }
  } }
  assert.deepEqual((await readWork({ api, folder: '/work/app', machine: 'this computer' })).rows.map((row) => row.name), ['Hold still'])
})

test('a list that cannot be read says why, and what to do', async () => {
  const api = { ready: true, call: async () => { throw Object.assign(new Error('GitHub CLI command failed: please run: gh auth login'), { status: 502 }) } }
  assert.equal((await readWork({ api, folder: '/work/app', machine: 'this computer' })).problem,
    'Not signed in to GitHub on this computer. Run gh auth login in a terminal there, then try again.')
})

test('a chat not opened yet can be pointed at, and an open one keeps its latest name', () => {
  const sessions = [{ id: 'aaaaaaaa-1', title: 'Old name', updated_at: 5 }, { id: 'bbbbbbbb-2', title: 'Never opened', updated_at: 9 }]
  const known = knownChats({ 'aaaaaaaa-1': { id: 'aaaaaaaa-1', title: 'New name' } }, sessions)
  assert.deepEqual(known.map((chat) => [chat.title, chat.updated_at]), [['New name', 5], ['Never opened', 9]])
  assert.deepEqual(mentionedChats(`Compare ${chatInsertion(sessions[1])}`, known), ['bbbbbbbb-2'])
})

test('the changes row counts files, and is off when there are none', () => {
  assert.deepEqual(changesHint(null), { hint: null, disabled: false })
  assert.deepEqual(changesHint(0), { hint: 'None', disabled: true })
  assert.equal(changesHint(1).hint, '1 file')
  assert.equal(changesHint(3).hint, '3 files')
  assert.equal(changesHint('old').disabled, true)
})
