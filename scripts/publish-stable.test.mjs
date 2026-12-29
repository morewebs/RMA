import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'

const bash = process.platform === 'win32'
  ? [process.env.ProgramFiles, 'C:/Program Files'].map((p) => join(p ?? '', 'Git/bin/bash.exe')).find(existsSync)
  : 'bash'
const tag = 'v0.6.18'
const repo = 'morewebs/RMA'

// Exercise the actual publisher against a GitHub stand-in that behaves as this
// repository does: a published release takes no new file, a draft does, and
// `releases/latest` follows the release last published as latest.
const mock = `
sleep() { :; }
gh() {
  echo "$*" >> calls
  local state; state="$(<mock/state)"
  case "$1 $2" in
    'release view')
      if [[ $state == none ]]; then echo 'release not found' >&2; return 1; fi
      if [[ $* == *isDraft* ]]; then echo "$state"; return 0; fi
      if [[ $* == *assets* ]]; then cat mock/names; return 0; fi ;;
    'release create')
      if [[ $state != none ]]; then echo "a release with the same tag name already exists: $3" >&2; return 1; fi
      echo draft > mock/state; return 0 ;;
    'release upload')
      if [[ $state == published ]]; then echo 'HTTP 422: Cannot upload assets to an immutable release.' >&2; return 1; fi
      local file="\${@: -1}" name
      name="\${file##*/}"
      cp "$file" "mock/files/$name"
      if [[ $name != "\${MOCK_DROP:-}" ]] && ! grep -qxF "$name" mock/names; then echo "$name" >> mock/names; fi
      return 0 ;;
    'release download')
      local dir=. prev=
      for a in "$@"; do [[ $prev == --dir ]] && dir="$a"; prev="$a"; done
      if [[ $3 == stable-v0.6.17 ]]; then
        mkdir -p "$dir"; echo old > "$dir/OpenRemote-universal.dmg"; echo old > "$dir/rma-cli-macos-universal"
        echo old > "$dir/openremote-daemon-macos-universal"; echo old > "$dir/openremote-daemon-macos-universal.sig"; return 0
      fi
      if [[ ! -f mock/files/latest.json ]]; then echo 'no assets match the file pattern' >&2; return 1; fi
      mkdir -p "$dir"; cp mock/files/latest.json "$dir/latest.json"; return 0 ;;
    'release edit')
      echo published > mock/state
      if [[ -z \${MOCK_LATEST_STAYS:-} ]]; then echo "$3" > mock/latest; fi
      return 0 ;;
    'api repos/${repo}/releases/latest')
      echo "$(<mock/latest)"; return 0 ;;
  esac
  echo "Unexpected gh command: $*" >&2
  return 1
}
`

const installers = [
  'OpenRemote-Setup-x64.exe', 'OpenRemote-Setup-x64.msi', 'OpenRemote-x86_64.AppImage', 'OpenRemote-amd64.deb',
  'OpenRemote-universal.dmg', 'OpenRemote-universal.apk', 'OpenRemote-arm64.apk', 'OpenRemote-armv7.apk',
]
const updates = ['OpenRemote-Setup-x64.exe', 'OpenRemote-x86_64.AppImage', 'OpenRemote-universal.app.tar.gz']
const daemons = [
  'openremote-daemon-windows-x64.exe', 'openremote-daemon-linux-x86_64', 'openremote-daemon-linux-aarch64',
  'openremote-daemon-macos-universal',
]
const mac = [
  'OpenRemote-universal.dmg', 'OpenRemote-universal.app.tar.gz', 'OpenRemote-universal.app.tar.gz.sig',
  'openremote-daemon-macos-universal', 'openremote-daemon-macos-universal.sig', 'SHA256SUMS-cli-macos-universal',
]

function publish(t, { args = [], tagName = tag, state = 'none', remote = null, without = [], drop = '', latestStays = false, noMac = false } = {}) {
  const cwd = mkdtempSync(join(tmpdir(), 'publish-stable-'))
  t.after(() => rmSync(cwd, { recursive: true, force: true }))
  mkdirSync(join(cwd, 'scripts'))
  for (const name of ['publish-stable.sh', 'release-check.mjs', 'updater-manifest.mjs', 'channel.mjs']) {
    copyFileSync(new URL(`./${name}`, import.meta.url), join(cwd, 'scripts', name))
  }
  writeFileSync(join(cwd, 'mock.bash'), mock)
  mkdirSync(join(cwd, 'release-notes'))
  writeFileSync(join(cwd, 'release-notes', `${tagName}.md`), '## RMA 0.6.18\n')
  // This run's artifacts, as the publish job downloads them.
  mkdirSync(join(cwd, 'assets'))
  const built = [
    ...installers,
    'OpenRemote-universal.app.tar.gz',
    ...[...updates, ...daemons].map((name) => `${name}.sig`),
    ...daemons, 'SHA256SUMS-cli-windows-x64', 'SHA256SUMS-cli-macos-universal',
    'RMA_0.6.18_x64-setup.exe', 'RMA_0.6.18_x64_en-US.msi', 'LICENSE', 'SHA256SUMS',
  ]
  for (const name of built.filter((n) => !without.includes(n))) {
    writeFileSync(join(cwd, 'assets', name), name.endsWith('.sig') ? `signature of ${name}` : name)
  }
  // The release, as GitHub holds it before this run.
  mkdirSync(join(cwd, 'mock', 'files'), { recursive: true })
  writeFileSync(join(cwd, 'mock', 'state'), `${state}\n`)
  writeFileSync(join(cwd, 'mock', 'latest'), 'stable-v0.6.17\n')
  writeFileSync(join(cwd, 'mock', 'names'), remote ? `${remote.names.join('\n')}\n` : '')
  if (remote?.manifest) writeFileSync(join(cwd, 'mock', 'files', 'latest.json'), JSON.stringify(remote.manifest))
  writeFileSync(join(cwd, 'calls'), '')
  writeFileSync(join(cwd, 'output'), '')

  const result = spawnSync(bash, ['scripts/publish-stable.sh', ...args], {
    // Generous: npm test also runs in the Windows release job, where Git Bash
    // starts each process slowly and test files run side by side.
    cwd, encoding: 'utf8', timeout: 90_000,
    env: {
      ...process.env, BASH_ENV: './mock.bash', TAG: tagName, GITHUB_REPOSITORY: repo, GITHUB_OUTPUT: 'output',
      MOCK_DROP: drop, MOCK_LATEST_STAYS: latestStays ? '1' : '',
      MAC_SKIPPED: noMac ? '1' : '',
    },
  })
  const calls = readFileSync(join(cwd, 'calls'), 'utf8').trim().split(/\r?\n/).filter(Boolean)
  const uploaded = join(cwd, 'mock', 'files', 'latest.json')
  return {
    status: result.status,
    stderr: `${result.stderr}${result.error?.message ?? ''}`,
    calls,
    writes: calls.filter((c) => /^release (create|upload|edit|delete)/.test(c)),
    feed: existsSync(uploaded) ? JSON.parse(readFileSync(uploaded, 'utf8')) : null,
    output: readFileSync(join(cwd, 'output'), 'utf8'),
    state: readFileSync(join(cwd, 'mock', 'state'), 'utf8').trim(),
  }
}

// A complete published release, by running the publisher once.
function publishedRelease(t) {
  const first = publish(t)
  assert.equal(first.status, 0, first.stderr)
  const names = first.calls
    .filter((c) => c.startsWith(`release upload ${tag} --clobber `))
    .map((c) => c.split('/').pop().split(' ').pop())
  return { names, manifest: first.feed }
}

test('a tag whose release is already published with files missing fails without creating or uploading', { skip: !bash }, (t) => {
  // The 0.6.17 collision: a release for the tag went live with no files
  // before the publish job ran, and every platform had built.
  const run = publish(t, { state: 'published', remote: { names: [] } })
  assert.equal(run.status, 1)
  assert.match(run.stderr, /already has a published release/)
  assert.match(run.stderr, /immutable/)
  assert.match(run.stderr, /macOS: RMA-universal\.dmg is missing/)
  assert.deepEqual(run.writes, [])
})

test('a fresh tag is published from a complete draft and becomes the latest release', { skip: !bash }, (t) => {
  const run = publish(t)
  assert.equal(run.status, 0, run.stderr)
  const create = run.calls.findIndex((c) => c.startsWith(`release create ${tag} --draft`))
  const edit = run.calls.indexOf(`release edit ${tag} --draft=false --latest`)
  assert.ok(create !== -1 && edit > create, run.calls.join('\n'))
  for (const name of [
    ...installers.flatMap((n) => [n, n.replace(/^OpenRemote-/, 'RMA-')]),
    ...[...updates, ...daemons].map((n) => `${n}.sig`),
    ...daemons,
    'OpenRemote-universal.app.tar.gz',
  ]) {
    const upload = run.calls.indexOf(`release upload ${tag} --clobber assets/${name}`)
    assert.ok(upload > create && upload < edit, `${name} is uploaded to the draft before it is published`)
  }
  const feed = run.calls.indexOf(`release upload ${tag} --clobber latest.json`)
  assert.ok(feed > create && feed < edit, 'latest.json rides in the draft')
  for (const key of ['windows-x86_64', 'linux-x86_64', 'darwin-x86_64', 'darwin-aarch64']) {
    assert.match(run.feed.platforms[key].url, new RegExp(`/releases/download/${tag}/`), key)
  }
  assert.equal(run.feed.platforms['darwin-aarch64'].url, `https://github.com/${repo}/releases/download/${tag}/OpenRemote-universal.app.tar.gz`)
  assert.ok(run.calls.findIndex((c) => c.startsWith(`api repos/${repo}/releases/latest`)) > edit, 'latest is checked once published')
  assert.equal(run.state, 'published')
})

test('a run that did not build the macOS files creates nothing and names them', { skip: !bash }, (t) => {
  const run = publish(t, { without: mac })
  assert.equal(run.status, 1)
  assert.match(run.stderr, /macOS: OpenRemote-universal\.dmg is missing/)
  assert.match(run.stderr, /macOS: RMA-universal\.dmg is missing/)
  assert.match(run.stderr, /macOS: OpenRemote-universal\.app\.tar\.gz\.sig is missing/)
  assert.match(run.stderr, /macOS: latest\.json has no darwin-aarch64 entry/)
  assert.deepEqual(run.writes, [])
})

test('with no Mac to build on, the rest is published and the last Mac downloads stay up', { skip: !bash }, (t) => {
  const run = publish(t, { without: mac, noMac: true })
  assert.equal(run.status, 0, run.stderr)
  assert.equal(run.state, 'published')
  assert.deepEqual(Object.keys(run.feed.platforms).sort(), ['linux-x86_64', 'windows-x86_64'], 'installed Mac apps are offered nothing')
  for (const name of ['OpenRemote-universal.dmg', 'RMA-universal.dmg', 'rma-cli-macos-universal', 'openremote-daemon-macos-universal.sig']) {
    assert.ok(run.writes.includes(`release upload ${tag} --clobber assets/${name}`), name)
  }
  assert.ok(run.writes.some((c) => c.startsWith('release create') && c.endsWith('notes.md')), 'the notes say so')
  // Published releases are final: a re-run has nothing left to do.
  const names = run.writes.filter((c) => c.startsWith('release upload')).map((c) => c.split('/').pop().split(' ').pop())
  const again = publish(t, { args: ['--preflight'], state: 'published', remote: { names, manifest: run.feed } })
  assert.equal(again.status, 0, again.stderr)
  assert.equal(again.output.trim(), 'skip=1')
})

test('a stable tag built without update signatures creates nothing', { skip: !bash }, (t) => {
  const run = publish(t, { without: updates.map((n) => `${n}.sig`) })
  assert.equal(run.status, 1)
  assert.match(run.stderr, /latest\.json is missing/)
  assert.deepEqual(run.writes, [])
})

test('a re-run over a complete published release changes nothing', { skip: !bash }, (t) => {
  const remote = publishedRelease(t)
  const run = publish(t, { state: 'published', remote })
  assert.equal(run.status, 0, run.stderr)
  assert.deepEqual(run.writes, [])
})

test('a draft left by an interrupted publish is completed rather than created again', { skip: !bash }, (t) => {
  const run = publish(t, { state: 'draft', remote: { names: ['OpenRemote-Setup-x64.exe'] } })
  assert.equal(run.status, 0, run.stderr)
  assert.ok(!run.writes.some((c) => c.startsWith('release create')), run.writes.join('\n'))
  assert.ok(run.writes.includes(`release upload ${tag} --clobber assets/RMA-universal.dmg`))
  assert.equal(run.writes.at(-1), `release edit ${tag} --draft=false --latest`)
})

test('a draft that comes out of the upload incomplete stays a draft', { skip: !bash }, (t) => {
  const run = publish(t, { drop: 'RMA-universal.dmg' })
  assert.equal(run.status, 1)
  assert.match(run.stderr, /macOS: RMA-universal\.dmg is missing/)
  assert.ok(!run.writes.some((c) => c.startsWith('release edit')), run.writes.join('\n'))
  assert.equal(run.state, 'draft')
})

test('a pre-release tag is published as a prerelease, with no feed and no claim on latest', { skip: !bash }, (t) => {
  const pre = 'v0.6.18-rc.1'
  const run = publish(t, { tagName: pre, latestStays: true })
  assert.equal(run.status, 0, run.stderr)
  assert.equal(run.writes.at(-1), `release edit ${pre} --draft=false --prerelease`)
  assert.ok(!run.writes.some((c) => c.endsWith(' latest.json') || c.includes('--latest')), run.writes.join('\n'))
  assert.ok(!run.calls.some((c) => c.startsWith(`api repos/${repo}/releases/latest`)), 'latest is left alone')
})

test('a published release that releases/latest does not resolve to fails the run', { skip: !bash }, (t) => {
  const run = publish(t, { latestStays: true })
  assert.equal(run.status, 1)
  assert.match(run.stderr, /releases\/latest resolves to stable-v0\.6\.17/)
})

test('the preflight stops a tag whose published release can never be completed', { skip: !bash }, (t) => {
  const run = publish(t, { args: ['--preflight'], state: 'published', remote: { names: [] } })
  assert.equal(run.status, 1)
  assert.match(run.stderr, /already has a published release/)
  assert.equal(run.output, '')
  assert.deepEqual(run.writes, [])
})

test('the preflight skips the builds for a complete published release and builds otherwise', { skip: !bash }, (t) => {
  const remote = publishedRelease(t)
  const done = publish(t, { args: ['--preflight'], state: 'published', remote })
  assert.equal(done.status, 0, done.stderr)
  assert.equal(done.output.trim(), 'skip=1')
  for (const state of ['none', 'draft']) {
    const run = publish(t, { args: ['--preflight'], state, remote: { names: [] } })
    assert.equal(run.status, 0, run.stderr)
    assert.equal(run.output, '', `${state}: every platform builds`)
    assert.deepEqual(run.writes, [])
  }
})

test('the release workflow decides once, before any build, whether the tag can be published', () => {
  const wf = readFileSync(new URL('../.github/workflows/release.yml', import.meta.url), 'utf8').replace(/\r\n/g, '\n')
  const job = (name, next) => wf.slice(wf.indexOf(`\n  ${name}:\n`), wf.indexOf(`\n  ${next}:\n`))
  const release = job('release', 'linux')
  assert.match(release, /\n {6}skip: \$\{\{ steps\.build\.outputs\.skip \}\}\n/)
  const gate = release.slice(release.indexOf('id: build\n'), release.indexOf('\n      - name:', release.indexOf('id: build\n')))
  assert.match(gate, /bash scripts\/publish-stable\.sh --preflight/)
  // It runs before the toolchains and the half hour of building.
  assert.ok(release.indexOf('publish-stable.sh --preflight') < release.indexOf('- run: npm ci'))
  {
    const name = 'android'
    const platform = job(name, 'macos')
    assert.match(platform, /if: github\.event_name != 'workflow_dispatch' && needs\.release\.outputs\.skip == '1'/, name)
    assert.doesNotMatch(platform, /gh release view/, `${name} does not decide on its own`)
  }
  assert.match(job('macos', 'publish'), /if: needs\.release\.outputs\.skip != '1'\n/)
})
