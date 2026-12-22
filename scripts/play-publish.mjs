#!/usr/bin/env node
// Decides what Google Play is missing and publishes it. The workflow is
// .github/workflows/play.yml; docs/play-publishing.md says why it works this way.
//
//   node scripts/play-publish.mjs plan                 what each track needs
//   node scripts/play-publish.mjs candidates           both builds, Play not asked
//   node scripts/play-publish.mjs publish <file.aab>   TARGET is one planned entry
//
// Both read PLAY_ACCESS_TOKEN. `plan` also reads git and `gh`.

import { execFileSync } from 'node:child_process'
import { appendFileSync, readFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'
import { androidNightlyConfig } from './channel.mjs'

const PACKAGE = 'space.moreweb.openremote'
const HOST = 'https://androidpublisher.googleapis.com'
const NOTES_LIMIT = 500

const STATE = 'RELEASE_LIFECYCLE_STATE_'

/// What to do with the newest stable release, given what the production track
/// holds. Google restarts a review from zero when a newer release replaces the
/// one being reviewed, so anything waiting on Google or on a person holds the
/// queue. The next run then takes whatever is newest by that time.
export function decideProduction(releases, versionCode) {
  const has = (state) => releases.filter((release) => release.releaseLifecycleState === STATE + state)
  const codes = (list) => list.flatMap((release) => (release.activeArtifacts ?? []).map((a) => Number(a.versionCode)))
  if (has('IN_REVIEW').length) return { action: 'wait', reason: 'a release is in review' }
  if (codes(has('NOT_APPROVED')).includes(versionCode)) {
    return { action: 'rejected', reason: `Google Play rejected version code ${versionCode}` }
  }
  if (has('APPROVED_NOT_PUBLISHED').length) {
    return { action: 'wait', reason: 'an approved release is waiting to be published in Play Console' }
  }
  if (has('NOT_SENT_FOR_REVIEW').length) {
    return { action: 'wait', reason: 'a release is waiting to be sent for review in Play Console' }
  }
  if (Math.max(0, ...codes(releases)) >= versionCode) {
    return { action: 'current', reason: `production already has version code ${versionCode} or newer` }
  }
  return { action: 'submit', reason: `production is behind version code ${versionCode}` }
}

export function decideInternal(track, versionCode) {
  const codes = (track.releases ?? []).flatMap((release) => (release.versionCodes ?? []).map(Number))
  return Math.max(0, ...codes) >= versionCode
    ? { action: 'current', reason: `internal testing already has version code ${versionCode} or newer` }
    : { action: 'submit', reason: `internal testing is behind version code ${versionCode}` }
}

export function latestNightlyTag(tags) {
  return tags.filter((tag) => /^nightly-\d{12}$/.test(tag)).sort().at(-1)
}

/// The top-level bullets of a release note, as plain text, keeping only whole
/// bullets that fit Play's limit.
export function releaseNotes(markdown, fallback = '') {
  let out = ''
  for (const line of markdown.split(/\r?\n/)) {
    if (!line.startsWith('- ')) continue
    const bullet = line.replace(/\[([^\]]*)\]\([^)]*\)/g, '$1').replace(/\*\*|`/g, '').trim()
    const next = out ? `${out}\n${bullet}` : bullet
    if (next.length <= NOTES_LIMIT) out = next
  }
  return out || fallback.slice(0, NOTES_LIMIT)
}

export function playClient({ token, packageName = PACKAGE, fetch = globalThis.fetch }) {
  if (!token) throw new Error('PLAY_ACCESS_TOKEN is not set')
  return async function call(method, path, { json, bytes } = {}) {
    const upload = bytes ? '/upload' : ''
    const headers = { authorization: `Bearer ${token}` }
    if (json) headers['content-type'] = 'application/json'
    if (bytes) headers['content-type'] = 'application/octet-stream'
    const response = await fetch(`${HOST}${upload}/androidpublisher/v3/applications/${packageName}${path}`, {
      method,
      headers,
      body: bytes ?? (json && JSON.stringify(json)),
    })
    const text = await response.text()
    if (response.ok) return text ? JSON.parse(text) : {}
    let error = {}
    try {
      error = JSON.parse(text).error ?? {}
    } catch {
      // Not every refusal is JSON; the raw text is reported below.
    }
    const failure = new Error(`Play API ${method} ${path}: ${response.status} ${error.message ?? text}`)
    failure.reason = error.details?.find((detail) => detail.reason)?.reason
    throw failure
  }
}

/// One edit: upload, put it on the track, commit. ERROR_IF_IN_REVIEW is the
/// point of the commit: Google's default cancels the running review instead.
export async function publishBundle(call, { track, bundle, versionCode, name, notes }) {
  const { id } = await call('POST', '/edits')
  const uploaded = await call('POST', `/edits/${id}/bundles?uploadType=media`, { bytes: bundle })
  if (Number(uploaded.versionCode) !== versionCode) {
    throw new Error(`the bundle has version code ${uploaded.versionCode}, expected ${versionCode}`)
  }
  const { defaultLanguage } = await call('GET', `/edits/${id}/details`)
  await call('PUT', `/edits/${id}/tracks/${track}`, {
    json: {
      track,
      releases: [{
        name,
        versionCodes: [String(versionCode)],
        status: 'completed',
        releaseNotes: [{ language: defaultLanguage, text: notes }],
      }],
    },
  })
  try {
    await call('POST', `/edits/${id}:commit?changesInReviewBehavior=ERROR_IF_IN_REVIEW`)
  } catch (error) {
    if (error.reason === 'CHANGES_ALREADY_IN_REVIEW') return 'waiting'
    throw error
  }
  return 'published'
}

const run = (command, args) => execFileSync(command, args, { encoding: 'utf8', maxBuffer: 16 * 1024 * 1024 }).trim()

function stableCandidate() {
  const tag = run('gh', ['release', 'view', '--json', 'tagName', '--jq', '.tagName'])
  const config = JSON.parse(run('git', ['show', `${tag}:src-tauri/tauri.conf.json`]))
  let markdown = ''
  try {
    markdown = run('git', ['show', `${tag}:release-notes/${tag}.md`])
  } catch {
    // A release without a notes file still ships, under its version.
  }
  return {
    track: 'production',
    ref: tag,
    versionName: config.version,
    versionCode: config.bundle.android.versionCode,
    notes: releaseNotes(markdown, `RMA ${config.version}`),
  }
}

function nightlyCandidate() {
  const releases = JSON.parse(run('gh', ['release', 'list', '--limit', '50', '--json', 'tagName,isDraft']))
  const tag = latestNightlyTag(releases.filter((release) => !release.isDraft).map((release) => release.tagName))
  if (!tag) return undefined
  const { version } = JSON.parse(run('gh', ['release', 'download', tag, '--pattern', 'latest.json', '--output', '-']))
  const ref = run('git', ['rev-list', '-n', '1', tag])
  return {
    track: 'internal',
    ref,
    versionName: version,
    versionCode: androidNightlyConfig(version).bundle.android.versionCode,
    notes: releaseNotes(`- ${run('git', ['log', '-1', '--format=%s', ref])}`, `RMA ${version}`),
  }
}

const emit = (targets, rejected = '') =>
  appendFileSync(process.env.GITHUB_OUTPUT, `targets=${JSON.stringify(targets)}\nrejected=${rejected}\n`)

async function candidates() {
  emit([stableCandidate(), nightlyCandidate()].filter(Boolean))
}

/// Each track is decided on its own, so a failure reading one never costs the
/// other its release.
export async function planTracks(tracks) {
  const plan = { targets: [], rejected: '', errors: [] }
  for (const track of tracks) {
    try {
      const { target, rejected } = await track()
      if (target) plan.targets.push(target)
      if (rejected) plan.rejected = rejected
    } catch (error) {
      plan.errors.push(error)
    }
  }
  return plan
}

async function planProduction(call) {
  const stable = stableCandidate()
  const { releases = [] } = await call('GET', '/tracks/production/releases')
  const { action, reason } = decideProduction(releases, stable.versionCode)
  console.log(`::notice title=Google Play production::${stable.versionName}: ${reason}`)
  if (action === 'submit') return { target: stable }
  return action === 'rejected' ? { rejected: stable.versionName } : {}
}

async function planInternal(call) {
  const nightly = nightlyCandidate()
  if (!nightly) return {}
  const { id } = await call('POST', '/edits')
  const track = await call('GET', `/edits/${id}/tracks/internal`)
  // Only read. An edit left behind expires by itself.
  await call('DELETE', `/edits/${id}`).catch(() => {})
  const { action, reason } = decideInternal(track, nightly.versionCode)
  console.log(`::notice title=Google Play internal testing::${nightly.versionName}: ${reason}`)
  return action === 'submit' ? { target: nightly } : {}
}

async function plan() {
  const call = playClient({ token: process.env.PLAY_ACCESS_TOKEN })
  const { targets, rejected, errors } = await planTracks([() => planProduction(call), () => planInternal(call)])
  emit(targets, rejected)
  if (errors.length) throw new AggregateError(errors, errors.map((error) => error.message).join('; '))
}

async function publish(path) {
  const call = playClient({ token: process.env.PLAY_ACCESS_TOKEN })
  const { track, versionName, versionCode, notes } = JSON.parse(process.env.TARGET)
  const result = await publishBundle(call, {
    track,
    bundle: readFileSync(path),
    versionCode,
    name: versionName,
    notes,
  })
  console.log(
    result === 'published'
      ? `::notice title=Google Play ${track}::published ${versionName} (${versionCode})`
      : `::warning title=Google Play ${track}::${versionName} waits: changes are already in review. A later run retries.`,
  )
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  const [command, path] = process.argv.slice(2)
  const commands = { plan, candidates, publish }
  if (!commands[command]) {
    console.error('usage: play-publish.mjs plan | candidates | publish <file.aab>')
    process.exit(2)
  }
  await commands[command](path)
}
