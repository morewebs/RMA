import test from 'node:test'
import assert from 'node:assert/strict'
import {
  decideInternal,
  decideProduction,
  latestNightlyTag,
  planTracks,
  playClient,
  publishBundle,
  releaseNotes,
} from './play-publish.mjs'

const release = (state, ...codes) => ({
  releaseLifecycleState: `RELEASE_LIFECYCLE_STATE_${state}`,
  activeArtifacts: codes.map((versionCode) => ({ versionCode })),
})

test('a newer stable release is submitted when nothing is waiting', () => {
  assert.equal(decideProduction([release('PUBLISHED', 27)], 33).action, 'submit')
  assert.equal(decideProduction([], 33).action, 'submit')
})

test('a release in review is never replaced, however much newer the candidate is', () => {
  assert.equal(decideProduction([release('PUBLISHED', 27), release('IN_REVIEW', 33)], 99).action, 'wait')
})

test('a release that needs a person in Play Console holds the queue', () => {
  assert.equal(decideProduction([release('APPROVED_NOT_PUBLISHED', 33)], 34).action, 'wait')
  assert.equal(decideProduction([release('NOT_SENT_FOR_REVIEW', 33)], 34).action, 'wait')
})

test('a version Play already has is not submitted again', () => {
  assert.equal(decideProduction([release('PUBLISHED', 33)], 33).action, 'current')
  assert.equal(decideProduction([release('PUBLISHED', 40)], 33).action, 'current')
})

test('a rejected version is reported, and a newer one still goes', () => {
  const releases = [release('PUBLISHED', 27), release('NOT_APPROVED', 33)]
  assert.equal(decideProduction(releases, 33).action, 'rejected')
  assert.equal(decideProduction(releases, 34).action, 'submit')
})

test('internal testing takes a nightly newer than what it has', () => {
  const track = { releases: [{ versionCodes: ['29800000'] }] }
  assert.equal(decideInternal(track, 29800001).action, 'submit')
  assert.equal(decideInternal(track, 29800000).action, 'current')
  assert.equal(decideInternal({}, 1).action, 'submit')
})

test('the newest nightly is picked by its stamp', () => {
  assert.equal(
    latestNightlyTag(['v0.6.19', 'nightly-202612201803', 'nightly-202612202057', 'nightly', 'nightly-202612181322']),
    'nightly-202612202057',
  )
  assert.equal(latestNightlyTag(['v1.0.0']), undefined)
})

test('release notes are whole plain-text bullets within the Play limit', () => {
  const markdown = [
    '## RMA 1.2.3',
    '',
    '- Run a **team** from [one place](https://example.com) with `rma`.',
    `- ${'x'.repeat(600)}`,
    '- Short one.',
  ].join('\n')
  assert.equal(releaseNotes(markdown), '- Run a team from one place with rma.\n- Short one.')
  assert.equal(releaseNotes('## Nothing to list', 'RMA 1.2.3'), 'RMA 1.2.3')
  assert.ok(releaseNotes(`- ${'y'.repeat(600)}`, 'z'.repeat(600)).length <= 500)
})

test('a track that cannot be read does not cost the other its release or its rejection', async () => {
  const plan = await planTracks([
    async () => ({ rejected: '1.2.3' }),
    async () => { throw new Error('no nightly manifest') },
    async () => ({ target: { track: 'internal' } }),
  ])
  assert.deepEqual(plan.targets, [{ track: 'internal' }])
  assert.equal(plan.rejected, '1.2.3')
  assert.deepEqual(plan.errors.map((error) => error.message), ['no nightly manifest'])
})

function fakePlay(commit = { status: 200, body: {} }) {
  const calls = []
  const reply = (status, body) => ({ ok: status < 300, status, text: async () => JSON.stringify(body) })
  const fetch = async (url, options = {}) => {
    calls.push({ url: String(url), method: options.method ?? 'GET', body: options.body })
    if (String(url).includes(':commit')) return reply(commit.status, commit.body)
    if (String(url).includes('/bundles')) return reply(200, { versionCode: 33 })
    if (String(url).endsWith('/edits')) return reply(200, { id: 'e1' })
    if (String(url).endsWith('/details')) return reply(200, { defaultLanguage: 'en-GB' })
    return reply(200, {})
  }
  return { calls, client: playClient({ token: 't', packageName: 'p', fetch }) }
}

const submission = { track: 'production', bundle: Buffer.from('aab'), versionCode: 33, name: '1.2.3', notes: 'n' }

test('a publish never cancels a review that is already running', async () => {
  const { calls, client } = fakePlay()
  assert.equal(await publishBundle(client, submission), 'published')
  const commit = calls.find((call) => call.url.includes(':commit'))
  assert.match(commit.url, /changesInReviewBehavior=ERROR_IF_IN_REVIEW/)
  const update = calls.find((call) => call.method === 'PUT')
  assert.match(update.url, /\/edits\/e1\/tracks\/production$/)
  assert.deepEqual(JSON.parse(update.body).releases, [
    { name: '1.2.3', versionCodes: ['33'], status: 'completed', releaseNotes: [{ language: 'en-GB', text: 'n' }] },
  ])
})

test('a commit refused because of a running review waits instead of failing', async () => {
  const { client } = fakePlay({
    status: 400,
    body: { error: { message: 'in review', details: [{ reason: 'CHANGES_ALREADY_IN_REVIEW' }] } },
  })
  assert.equal(await publishBundle(client, submission), 'waiting')
})

test('any other refusal fails loudly', async () => {
  const { client } = fakePlay({ status: 403, body: { error: { message: 'no permission' } } })
  await assert.rejects(publishBundle(client, submission), /403.*no permission/)
})

test('a bundle that carries a different version code is not committed', async () => {
  const { calls, client } = fakePlay()
  await assert.rejects(publishBundle(client, { ...submission, versionCode: 34 }), /version code 33.*34/)
  assert.ok(!calls.some((call) => call.url.includes(':commit')))
})
