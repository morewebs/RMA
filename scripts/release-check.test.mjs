import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'

import { PLATFORMS, releaseProblems, requiredNames } from './release-check.mjs'
import { UPDATE_ASSETS, updaterManifest } from './updater-manifest.mjs'

const repo = 'morewebs/RMA'
const tag = 'v0.6.18'

// Everything a complete stable release carries, built from the same tables the
// check reads, so a name added there is exercised here.
function completeRelease({ releaseTag = tag, without = [] } = {}) {
  const names = [...requiredNames(releaseTag), 'LICENSE'].filter((n) => !without.includes(n))
  const sigs = {}
  for (const name of Object.keys(UPDATE_ASSETS)) {
    if (!without.includes(`${name}.sig`)) sigs[name] = `signature of ${name}`
  }
  const manifest = updaterManifest({ tag: releaseTag, repo, sigs })
  return { names, manifest }
}

test('a release with every platform, alias, update file and feed entry passes', () => {
  const { names, manifest } = completeRelease()
  assert.deepEqual(releaseProblems({ tag, repo, names, manifest }), [])
})

test('a release built without its macOS files names each one that is missing', () => {
  // The shape 0.6.17 shipped in: Windows, Linux and Android, and a feed with
  // no darwin entry.
  const mac = ['OpenRemote-universal.dmg', 'RMA-universal.dmg', 'OpenRemote-universal.app.tar.gz', 'OpenRemote-universal.app.tar.gz.sig',
    'openremote-daemon-macos-universal', 'openremote-daemon-macos-universal.sig', 'SHA256SUMS-cli-macos-universal']
  const { names, manifest } = completeRelease({ without: mac })
  const problems = releaseProblems({ tag, repo, names, manifest })
  for (const name of mac) {
    assert.ok(problems.some((p) => p.startsWith('macOS:') && p.includes(name)), `${name} is reported: ${problems.join('; ')}`)
  }
  for (const key of ['darwin-x86_64', 'darwin-aarch64']) {
    assert.ok(problems.some((p) => p.startsWith('macOS:') && p.includes(key)), `${key} is reported: ${problems.join('; ')}`)
  }
  assert.ok(!problems.some((p) => /^(Windows|Linux|Android):/.test(p)), problems.join('; '))
})

test('a version-free installer without its RMA- alias is incomplete', () => {
  // The public download links use the RMA- names.
  const { names, manifest } = completeRelease({ without: ['RMA-universal.dmg'] })
  assert.deepEqual(releaseProblems({ tag, repo, names, manifest }), ['macOS: RMA-universal.dmg is missing'])
})

test('a release without the signature of a server program is incomplete', () => {
  // A machine takes no update that it cannot check.
  const { names, manifest } = completeRelease({ without: ['openremote-daemon-linux-aarch64.sig', 'SHA256SUMS-cli-windows-x64'] })
  assert.deepEqual(releaseProblems({ tag, repo, names, manifest }), [
    'Windows: SHA256SUMS-cli-windows-x64 is missing',
    'Linux: openremote-daemon-linux-aarch64.sig is missing',
  ])
})

test('a stable release needs latest.json', () => {
  const { names } = completeRelease({ without: ['latest.json'] })
  const problems = releaseProblems({ tag, repo, names, manifest: null })
  assert.ok(problems.some((p) => p.includes('latest.json')), problems.join('; '))
})

test('a feed that points at another release does not count', () => {
  // A manifest written for an older tag (or a hand-made one) names files
  // that this release's page does not serve from its own URLs.
  const { names } = completeRelease()
  const { manifest } = completeRelease({ releaseTag: 'v0.6.16' })
  const problems = releaseProblems({ tag, repo, names, manifest })
  assert.ok(problems.some((p) => p.includes('0.6.16')), problems.join('; '))
  assert.ok(problems.some((p) => p.includes('windows-x86_64')), problems.join('; '))
})

test('a feed entry for an update file the release lacks is reported', () => {
  const { manifest } = completeRelease()
  const { names } = completeRelease({ without: ['OpenRemote-x86_64.AppImage', 'RMA-x86_64.AppImage'] })
  const problems = releaseProblems({ tag, repo, names, manifest })
  assert.ok(problems.includes('Linux: OpenRemote-x86_64.AppImage is missing'), problems.join('; '))
})

test('a pre-release tag needs its installers but no latest.json', () => {
  const pre = 'v0.6.18-rc.1'
  const names = requiredNames(pre)
  assert.equal(names.includes('latest.json'), false)
  assert.deepEqual(releaseProblems({ tag: pre, repo, names, manifest: null }), [])
})

test('every update file the feed maps belongs to a platform the check covers', () => {
  const covered = Object.values(PLATFORMS).flatMap((p) => (p.update ? [p.update] : []))
  assert.deepEqual(covered.sort(), Object.keys(UPDATE_ASSETS).sort())
  for (const platform of Object.values(PLATFORMS)) {
    for (const name of platform.installers) assert.match(name, /^OpenRemote-/)
  }
})

test('the command line exits non-zero and names the gaps, or confirms a complete release', () => {
  const dir = mkdtempSync(join(tmpdir(), 'release-check-'))
  try {
    const script = fileURLToPath(new URL('./release-check.mjs', import.meta.url))
    const run = (names, manifest) => {
      writeFileSync(join(dir, 'names'), `${names.join('\n')}\n`)
      const args = [script, tag, repo, join(dir, 'names')]
      if (manifest) {
        writeFileSync(join(dir, 'latest.json'), JSON.stringify(manifest))
        args.push(join(dir, 'latest.json'))
      }
      return spawnSync(process.execPath, args, { encoding: 'utf8' })
    }
    const complete = completeRelease()
    const ok = run(complete.names, complete.manifest)
    assert.equal(ok.status, 0, ok.stderr)
    const short = completeRelease({ without: ['RMA-universal.dmg'] })
    const bad = run(short.names, short.manifest)
    assert.equal(bad.status, 1)
    assert.match(bad.stderr, /macOS: RMA-universal\.dmg is missing/)
  } finally {
    rmSync(dir, { recursive: true, force: true })
  }
})
