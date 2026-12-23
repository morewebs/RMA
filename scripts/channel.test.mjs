import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import test from 'node:test'
import {
  androidNightlyConfig,
  compareSemver,
  mergeConfig,
  nightlyBehindStable,
  nightlyConfig,
  nightlyVersion,
  parseNightlyVersion,
  planNightly,
  stampFor,
} from './channel.mjs'

const here = dirname(fileURLToPath(import.meta.url))
const root = join(here, '..')
const readRepoJson = (path) => JSON.parse(readFileSync(join(root, path), 'utf8'))

const NIGHTLY_FEED = 'https://raw.githubusercontent.com/morewebs/RMA/nightly-feed/latest.json'
const DATE = new Date('2026-11-13T02:15:00Z')

test('the stamp is the UTC minute', () => {
  assert.equal(stampFor(DATE), '202611130215')
  assert.equal(stampFor(new Date('2026-12-31T23:59:59Z')), '202612312359')
  assert.equal(stampFor(new Date('2027-01-01T00:00:00Z')), '202701010000')
})

test('the stamp reads UTC even in a zone far from it', () => {
  // A child process takes its zone at start, so the zone is set for it alone.
  // Kiritimati is UTC+14: local hours would read 16:15 for the same instant.
  const url = pathToFileURL(join(here, 'channel.mjs')).href
  const script = `const { stampFor } = await import(${JSON.stringify(url)}); process.stdout.write(stampFor(new Date("2026-11-13T02:15:00Z")))`
  const out = execFileSync(process.execPath, ['--input-type=module', '-e', script], {
    env: { ...process.env, TZ: 'Pacific/Kiritimati' },
    encoding: 'utf8',
  })
  assert.equal(out, '202611130215')
})

test('an invalid date is refused', () => {
  assert.throws(() => stampFor(new Date('not a date')), /valid Date/)
  assert.throws(() => stampFor('2026-11-13'), /valid Date/)
})

test('a nightly version is the base with its patch raised by one, and the stamp', () => {
  assert.equal(nightlyVersion('0.5.0', DATE), '0.5.1-nightly.202611130215')
  assert.equal(nightlyVersion('1.9.9', DATE), '1.9.10-nightly.202611130215')
})

test('a base that is not a plain X.Y.Z version is refused', () => {
  for (const bad of ['0.5', 'v0.5.0', '0.5.0-rc.1', '0.5.0.1', '', undefined]) {
    assert.throws(() => nightlyVersion(bad, DATE), /not a plain X\.Y\.Z/, String(bad))
  }
})

test('a nightly version parses, and every malformed one is refused', () => {
  assert.deepEqual(parseNightlyVersion('0.5.1-nightly.202611130215'), { base: '0.5.1', stamp: '202611130215' })
  const bad = [
    '0.5.1',
    '0.5.1-nightly.20261113021', // eleven digits
    '0.5.1-nightly.2026111302150', // thirteen digits
    '0.5.1-nightly.202613130215', // month 13
    '0.5.1-nightly.202611320215', // day 32
    '0.5.1-nightly.202611132415', // hour 24
    '0.5.1-nightly.202611130260', // minute 60
    'v0.5.1-nightly.202611130215',
    '0.5.1-nightly.202611130215.1',
    '0.5.1-beta.202611130215',
  ]
  for (const version of bad) {
    assert.throws(() => parseNightlyVersion(version), /not a nightly version/, version)
  }
})

test('the plan is one version and the stamp of the same instant', () => {
  const plan = planNightly({ baseVersion: '0.5.0', date: DATE })
  assert.deepEqual(plan, { version: '0.5.1-nightly.202611130215', stamp: '202611130215' })
})

test('nightly versions sort as semver pre-releases, between the stables around them', () => {
  const order = [
    '0.4.9',
    '0.5.0',
    '0.5.1-nightly.202611130215',
    '0.5.1-nightly.202611131000',
    '0.5.1-nightly.202611200000',
    '0.5.1',
    '0.5.2-nightly.202611140000',
  ]
  const scrambled = [order[4], order[0], order[6], order[2], order[5], order[1], order[3]]
  assert.deepEqual([...scrambled].sort(compareSemver), order)
  // A nightly is newer than the stable it follows and older than the next one.
  assert.ok(compareSemver('0.5.1-nightly.202611130215', '0.5.0') > 0)
  assert.ok(compareSemver('0.5.1-nightly.202611130215', '0.5.1') < 0)
})

test('nightlyBehindStable detects when the nightly feed lags behind a stable release', () => {
  assert.equal(nightlyBehindStable('', '0.6.16'), true)
  assert.equal(nightlyBehindStable('0.6.15-nightly.202612091014', '0.6.16'), true)
  assert.equal(nightlyBehindStable('0.6.16-nightly.202612091059', '0.6.16'), true)
  assert.equal(nightlyBehindStable('0.6.17-nightly.202612091105', '0.6.16'), false)
  assert.equal(nightlyBehindStable('0.7.0-nightly.202612091105', '0.6.16'), false)
  assert.throws(() => nightlyBehindStable('0.6.15-nightly.202612091014', 'v0.6.16'), /not a plain X\.Y\.Z/)
  assert.throws(() => nightlyBehindStable('0.6.15', '0.6.16'), /not a nightly version/)

  const behindOut = execFileSync(
    process.execPath,
    [join(root, 'scripts', 'channel.mjs'), 'behind-stable', '0.6.16', '0.6.15-nightly.202612091014'],
    { encoding: 'utf8' },
  )
  assert.equal(behindOut, 'behind=1\n')
  const currentOut = execFileSync(
    process.execPath,
    [join(root, 'scripts', 'channel.mjs'), 'behind-stable', '0.6.16', '0.6.17-nightly.202612091105'],
    { encoding: 'utf8' },
  )
  assert.equal(currentOut, 'behind=0\n')
})

test('mergeConfig merges objects, replaces arrays and scalars, and removes on null', () => {
  const base = { a: { b: 1, c: 2 }, list: [1, 2], gone: 1, keep: 'x' }
  const merged = mergeConfig(base, { a: { c: 3, d: 4 }, list: [9], gone: null })
  assert.deepEqual(merged, { a: { b: 1, c: 3, d: 4 }, list: [9], keep: 'x' })
  assert.deepEqual(base, { a: { b: 1, c: 2 }, list: [1, 2], gone: 1, keep: 'x' }, 'the base is not mutated')
})

test('the nightly config takes the overlay identity, the nightly version and the artifacts flag', () => {
  const base = readRepoJson('src-tauri/tauri.conf.json')
  const overlay = readRepoJson('src-tauri/tauri.nightly.conf.json')
  const before = JSON.stringify(base)
  const config = nightlyConfig({ base, overlay, version: '0.5.1-nightly.202611130215' })
  assert.equal(config.productName, 'RMA Nightly')
  assert.equal(config.identifier, 'space.moreweb.openremote.nightly')
  assert.equal(config.version, '0.5.1-nightly.202611130215')
  assert.deepEqual(config.plugins.updater.endpoints, [NIGHTLY_FEED])
  assert.equal(config.bundle.createUpdaterArtifacts, true)
  // Everything the overlay does not name is the stable config, unchanged.
  assert.deepEqual(config.build, base.build)
  assert.deepEqual(config.app, base.app)
  assert.equal(config.bundle.copyright, base.bundle.copyright)
  assert.equal(JSON.stringify(base), before, 'the base is not mutated')
})

test('the overlay on disk never carries a version, since the build sets it', () => {
  const overlay = readRepoJson('src-tauri/tauri.nightly.conf.json')
  assert.equal('version' in overlay, false)
})

test('desktop nightly builds and the Android updater check the same feed', () => {
  const read = (path) => readFileSync(join(root, path), 'utf8')
  const android = read('src-tauri/gen/android/app/src/main/java/space/moreweb/openremote/NightlyUpdatePlugin.kt')
  const ci = read('.github/workflows/ci.yml')
  const release = read('.github/workflows/release.yml')
  assert.ok(android.includes(`NIGHTLY_FEED = "${NIGHTLY_FEED}"`))
  assert.ok(android.includes('download(NIGHTLY_FEED)'))
  assert.equal(ci.split(`grep -aFq '${NIGHTLY_FEED}'`).length - 1, 2)
  assert.equal(release.split(`grep -aFq '${NIGHTLY_FEED}'`).length - 1, 2)
})

test('stable releases publish a matching nightly companion without blocking stable', () => {
  const ci = readFileSync(join(root, '.github/workflows/ci.yml'), 'utf8').replace(/\r\n/g, '\n')
  const release = readFileSync(join(root, '.github/workflows/release.yml'), 'utf8').replace(/\r\n/g, '\n')
  assert.match(ci, /group: nightly-publish\n\s+cancel-in-progress: false/)
  assert.match(release, /group: nightly-publish\n\s+cancel-in-progress: false/)
  assert.match(release, /node scripts\/channel\.mjs behind-stable/)
  for (const id of ['nightly_windows', 'nightly_linux', 'nightly_android']) {
    const start = release.indexOf(`id: ${id}\n`)
    assert.ok(start > 0, `${id} step exists in release.yml`)
    const block = release.slice(start, start + 300)
    assert.match(block, /continue-on-error: true/, `${id} never blocks stable release`)
  }
  const publishNightly = release.slice(release.indexOf('\n  publish-nightly:\n'))
  assert.match(publishNightly, /needs: \[release, linux, android, publish\]/)
  assert.match(publishNightly, /if: github\.event_name != 'workflow_dispatch' && needs\.release\.outputs\.nightly_version != ''/)
  assert.match(publishNightly, /bash scripts\/publish-nightly\.sh/)
})

test('CI and Nightly are merged in ci.yml with publishing gated on every CI check', () => {
  assert.equal(existsSync(join(root, '.github/workflows/nightly.yml')), false, 'nightly.yml is folded into ci.yml')
  const wf = readFileSync(join(root, '.github/workflows/ci.yml'), 'utf8').replace(/\r\n/g, '\n')
  assert.doesNotMatch(wf, /^ {2}workflow_run:/m)
  assert.match(wf, /^ {2}workflow_dispatch:/m)
  assert.match(wf, /cancel-in-progress: \$\{\{ github\.event_name == 'pull_request' \}\}/)

  const jobs = [...wf.slice(wf.indexOf('\njobs:\n')).matchAll(/^ {2}([a-z-]+):\n/gm)].map((m) => m[1])
  assert.deepEqual(jobs, [
    'console',
    'daemon',
    'ssh-plugin',
    'macos',
    'nightly-plan',
    'shell',
    'msrv',
    'security',
    'nightly-android-lib',
    'nightly-android',
    'nightly-publish',
  ])

  const plan = wf.slice(wf.indexOf('\n  nightly-plan:\n'), wf.indexOf('\n  shell:\n'))
  assert.match(plan, /github\.ref == 'refs\/heads\/main'/)
  assert.match(plan, /github\.event_name == 'push' \|\| github\.event_name == 'workflow_dispatch'/)

  const shell = wf.slice(wf.indexOf('\n  shell:\n'), wf.indexOf('\n  msrv:\n'))
  assert.match(shell, /needs: nightly-plan/)
  assert.match(shell, /if: \$\{\{ !cancelled\(\) \}\}/)
  assert.ok(shell.indexOf('cargo test --locked') < shell.indexOf('OR_RELEASE=1 node scripts/sync-daemon.mjs'))
  // Every step that reads a nightly signing secret is gated on nightly-plan succeeding.
  const signingBlocks = shell.split('\n      - ').filter((b) => b.includes('NIGHTLY_TAURI_SIGNING_PRIVATE_KEY'))
  assert.equal(signingBlocks.length, 3, 'windows build, windows delta, and linux build')
  for (const block of signingBlocks) {
    assert.match(block, /if: needs\.nightly-plan\.result == 'success'/)
  }

  const android = wf.slice(wf.indexOf('\n  nightly-android:\n'), wf.indexOf('\n  nightly-publish:\n'))
  assert.match(android, /needs: \[nightly-plan, nightly-android-lib\]/)
  assert.match(android, /cache: gradle/)
  assert.match(android, /sh \.\/gradlew assembleUniversalRelease assembleArmRelease/)

  const publish = wf.slice(wf.indexOf('\n  nightly-publish:\n'))
  for (const dep of ['console', 'daemon', 'ssh-plugin', 'macos', 'shell', 'msrv', 'security', 'nightly-plan', 'nightly-android']) {
    assert.ok(publish.includes(`      - ${dep}\n`), `nightly-publish needs ${dep}`)
  }
  assert.equal((wf.match(/^[^#\n]*macos-latest/gm) ?? []).length, 0, 'the Mac checks are in mac.yml, which may find no Mac')
  assert.match(publish, /github\.ref == 'refs\/heads\/main'/)
  assert.equal((wf.match(/contents: write/g) ?? []).length, 1, 'only nightly-publish gets write permission')
  assert.ok(publish.includes('contents: write'))
})

test('a nightly config that shares the stable identity or feed is refused', () => {
  const base = readRepoJson('src-tauri/tauri.conf.json')
  const overlay = readRepoJson('src-tauri/tauri.nightly.conf.json')
  const version = '0.5.1-nightly.202611130215'
  assert.throws(
    () => nightlyConfig({ base, overlay: { ...overlay, identifier: base.identifier }, version }),
    /identifier must differ/,
  )
  assert.throws(
    () => nightlyConfig({ base, overlay: { ...overlay, productName: base.productName }, version }),
    /product name must differ/,
  )
  const stableFeed = { plugins: { updater: { endpoints: [base.plugins.updater.endpoints[0]] } } }
  assert.throws(() => nightlyConfig({ base, overlay: { ...overlay, ...stableFeed }, version }), /nightly feed/)
  assert.throws(
    () => nightlyConfig({ base, overlay: { ...overlay, plugins: { updater: { endpoints: [] } } }, version }),
    /nightly feed/,
  )
  assert.throws(() => nightlyConfig({ base, overlay, version: '0.5.0' }), /not a nightly version/)
})

test('the CLI plans a version and stamp, and writes the config to the path it is given', () => {
  const plan = execFileSync(process.execPath, [join(root, 'scripts', 'channel.mjs'), 'plan'], { encoding: 'utf8' })
  const m = /^version=(\d+\.\d+\.\d+-nightly\.(\d{12}))\nstamp=(\d{12})\n$/.exec(plan)
  assert.ok(m, `plan output: ${JSON.stringify(plan)}`)
  assert.equal(m[2], m[3], 'the version and the stamp agree')

  const dir = mkdtempSync(join(tmpdir(), 'channel-test-'))
  try {
    const out = join(dir, 'nested', 'nightly.json')
    execFileSync(process.execPath, [join(root, 'scripts', 'channel.mjs'), 'config', '0.5.1-nightly.202611130215', out], {
      encoding: 'utf8',
    })
    const written = JSON.parse(readFileSync(out, 'utf8'))
    assert.equal(written.version, '0.5.1-nightly.202611130215')
    assert.equal(written.identifier, 'space.moreweb.openremote.nightly')
  } finally {
    rmSync(dir, { recursive: true, force: true })
  }
})

test('Android nightlies use the release stamp for an increasing version code', () => {
  const version = '0.6.8-nightly.202611180447'
  const config = androidNightlyConfig(version)
  assert.equal(config.version, version)
  assert.equal(config.bundle.android.versionCode, Date.parse('2026-11-18T04:47:00Z') / 60_000)
  assert.equal(androidNightlyConfig('0.6.9-nightly.202611180448').bundle.android.versionCode,
    config.bundle.android.versionCode + 1)
  assert.throws(() => androidNightlyConfig('0.6.8-nightly.202602300447'), /invalid nightly stamp/)
})

test('desktop bundles use RMA branding while keeping upgrade continuity', () => {
  const base = readRepoJson('src-tauri/tauri.conf.json')
  const overlay = readRepoJson('src-tauri/tauri.nightly.conf.json')
  const hooks = readFileSync(join(root, 'src-tauri/nsis/hooks.nsh'), 'utf8')
  const release = readFileSync(join(root, '.github/workflows/release.yml'), 'utf8')

  assert.equal(base.productName, 'RMA')
  assert.equal(base.identifier, 'space.moreweb.openremote')
  assert.equal(overlay.productName, 'RMA Nightly')
  assert.equal(overlay.identifier, 'space.moreweb.openremote.nightly')
  // Pinned to the legacy OpenRemote UUIDv5 so MSI upgrades replace in place.
  assert.equal(base.bundle.windows.wix.upgradeCode, 'b46a903a-ce8d-5b43-85a7-bd2e34f9697e')
  assert.equal(base.bundle.windows.nsis.installerHooks, 'nsis/hooks.nsh')

  // NSIS hooks migrate pre-rebrand OpenRemote installs even during /UPDATE.
  assert.match(hooks, /!macro NSIS_HOOK_PREINSTALL/)
  assert.match(hooks, /!macro NSIS_HOOK_POSTINSTALL/)
  assert.match(hooks, /!macro NSIS_HOOK_POSTUNINSTALL/)
  assert.match(hooks, /"OpenRemote"/)
  assert.match(hooks, /"OpenRemote Nightly"/)
  assert.match(hooks, /CreateShortcut "\$SMPROGRAMS\\\$\{PRODUCTNAME\}\.lnk"/)
  assert.match(hooks, /\$UpdateMode = 1/)

  // The rebuild-skip decision is the release check, which wants every
  // version-free installer under both its legacy OpenRemote- name and its
  // RMA- name (scripts/release-check.test.mjs), while the legacy updater
  // asset names stay intact.
  assert.match(release, /bash scripts\/publish-stable\.sh --preflight/)
  assert.match(release, /OpenRemote-Setup-x64\.exe/)
})
