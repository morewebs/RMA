import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'

const bash = process.platform === 'win32'
  ? [process.env.ProgramFiles, 'C:/Program Files'].map((p) => join(p ?? '', 'Git/bin/bash.exe')).find(existsSync)
  : 'bash'
const stamp = '202612072231'
const tag = `nightly-${stamp}`
const version = `0.6.11-nightly.${stamp}`
const repo = 'repos/morewebs/RMA'

function downloadInstallers(t, { permanentFailure = false } = {}) {
  const cwd = mkdtempSync(join(tmpdir(), 'nightly-installers-'))
  t.after(() => rmSync(cwd, { recursive: true, force: true }))
  const workflow = readFileSync(new URL('../.github/workflows/ci.yml', import.meta.url), 'utf8').replace(/\r\n/g, '\n')
  const step = workflow.split("      - name: this run's installers\n        run: |\n")[1]?.split(/^      \S/m)[0]
  assert.ok(step, 'the nightly publisher downloads this run’s installers')
  writeFileSync(join(cwd, 'download.sh'), step.replace(/^ {10}/gm, ''))
  writeFileSync(join(cwd, 'mock.bash'), `
sleep() { :; }
gh() {
  [[ "$1 $2 $3 $4 $6" == 'run download 123 -n -D' ]] || return 2
  local artifact=$5 dest=$7
  echo "$artifact" >> calls
  if [[ $artifact == nightly-android ]]; then
    if [[ ! -f attempted || $PERMANENT_FAILURE == true ]]; then
      touch attempted
      echo partial > "$dest/partial.apk"
      echo 'HTTP 502: Server Error' >&2
      return 1
    fi
  fi
  echo complete > "$dest/$artifact"
}
`)
  const result = spawnSync(bash, ['download.sh'], {
    cwd, encoding: 'utf8', timeout: 10_000,
    env: { ...process.env, BASH_ENV: './mock.bash', GITHUB_RUN_ID: '123', RUNNER_TEMP: '.', PERMANENT_FAILURE: String(permanentFailure) },
  })
  const calls = readFileSync(join(cwd, 'calls'), 'utf8').trim().split(/\r?\n/)
  return { cwd, calls, result }
}

test('the nightly publisher retries a 502 without staging partial installers or re-downloading other platforms', { skip: !bash }, (t) => {
  const { cwd, calls, result } = downloadInstallers(t)
  assert.equal(result.status, 0, result.error?.message ?? result.stderr)
  assert.deepEqual(calls, ['nightly-windows', 'nightly-linux', 'nightly-android', 'nightly-android'])
  assert.ok(!existsSync(join(cwd, 'assets', 'partial.apk')))
  assert.equal(readFileSync(join(cwd, 'assets', 'nightly-android'), 'utf8').trim(), 'complete')
})

test('the nightly publisher fails after bounded retries when an installer cannot be downloaded', { skip: !bash }, (t) => {
  const { cwd, calls, result } = downloadInstallers(t, { permanentFailure: true })
  assert.equal(result.status, 1, result.error?.message ?? result.stderr)
  assert.match(result.stderr, /HTTP 502/)
  assert.equal(calls.filter((name) => name === 'nightly-android').length, 4)
  assert.ok(!existsSync(join(cwd, 'assets', 'partial.apk')))
})

// Exercise the actual publisher. Every gh invocation is intercepted, including
// the legacy rolling release, which rejects asset mutations as GitHub did.
const mock = `
sleep() { :; }
gh() {
  echo "$*" >> calls
  case "$1 $2 $3" in
    'release upload nightly')
      echo 'HTTP 422: Cannot delete asset from an immutable release' >&2; return 1 ;;
    'release view nightly')
      if [[ $* == *isDraft* ]]; then echo false; else echo 'OpenRemote nightly 0.6.11-nightly.202612062115'; fi ;;
    'release view ${tag}')
      if [[ $MOCK_DATED_STATE == missing ]]; then return 1; fi
      echo "$MOCK_DATED_STATE" ;;
    'release create ${tag}') echo true ;;
    'release upload ${tag}')
      if [[ $MOCK_BAD_UPLOAD == "$5" ]]; then echo 'upload interrupted' >&2; return 1; fi ;;
    'release edit ${tag}') : ;;
    'release download ${tag}') cp published.json latest.json ;;
    'api ${repo}/git/matching-refs/heads/nightly-feed --jq')
      if [[ -n $MOCK_FEED_VERSION ]]; then echo refs/heads/nightly-feed; fi ;;
    'api --method POST') : ;;
    'api ${repo}/contents?ref=nightly-feed --jq')
      if [[ -n $MOCK_FEED_VERSION ]]; then echo previous-feed-sha; fi ;;
    'api ${repo}/git/blobs/previous-feed-sha --jq')
      printf '{"version":"%s"}' "$MOCK_FEED_VERSION" | base64 ;;
    'api --method PUT') printf '%s\n' "$@" > feed-write ;;
    *) echo "Unexpected gh command: $*" >&2; return 1 ;;
  esac
}
`

function publish(t, { previous = '', dated = 'missing', badUpload = '' } = {}) {
  const cwd = mkdtempSync(join(tmpdir(), 'publish-nightly-'))
  t.after(() => rmSync(cwd, { recursive: true, force: true }))
  copyFileSync(new URL('./publish-nightly.sh', import.meta.url), join(cwd, 'publish.sh'))
  writeFileSync(join(cwd, 'mock.bash'), mock)
  mkdirSync(join(cwd, 'assets'))
  for (const suffix of ['Setup-x64.exe', 'Setup-x64.exe.sig', 'x86_64.AppImage', 'x86_64.AppImage.sig', 'universal.apk', 'arm64.apk', 'armv7.apk']) {
    writeFileSync(join(cwd, 'assets', `OpenRemote-Nightly-${suffix}`), 'asset')
  }
  writeFileSync(join(cwd, 'latest.json'), JSON.stringify({ version, signature: 'rebuilt' }))
  writeFileSync(join(cwd, 'published.json'), JSON.stringify({ version, signature: 'published' }))
  writeFileSync(join(cwd, 'nightly-notes.md'), 'notes')
  const result = spawnSync(bash, ['publish.sh'], {
    cwd, encoding: 'utf8', timeout: 10_000,
    env: { ...process.env, BASH_ENV: './mock.bash', STAMP: stamp, VERSION: version, SHA: '1'.repeat(40),
      GITHUB_REPOSITORY: 'morewebs/RMA', MOCK_DATED_STATE: dated, MOCK_FEED_VERSION: previous, MOCK_BAD_UPLOAD: badUpload },
  })
  assert.equal(result.status, badUpload ? 1 : 0, result.error?.message ?? result.stderr)
  const calls = readFileSync(join(cwd, 'calls'), 'utf8').trim().split(/\r?\n/)
  const write = join(cwd, 'feed-write')
  const fields = existsSync(write) ? readFileSync(write, 'utf8').trim().split(/\r?\n/) : []
  const content = fields.find((arg) => arg.startsWith('content='))?.slice('content='.length)
  return { calls, fields, feed: content && JSON.parse(Buffer.from(content, 'base64').toString()) }
}

test('publishes a complete dated draft before advancing the feed without touching the immutable rolling release', { skip: !bash }, (t) => {
  const { calls, fields, feed } = publish(t)
  const upload = calls.indexOf(`release upload ${tag} --clobber latest.json`)
  const release = calls.indexOf(`release edit ${tag} --draft=false`)
  const advance = calls.findIndex((call) => call.startsWith(`api --method PUT ${repo}/contents/latest.json `))
  assert.ok(upload !== -1 && upload < release && release < advance, calls.join('\n'))
  for (const suffix of ['Setup-x64.exe', 'x86_64.AppImage', 'universal.apk', 'arm64.apk', 'armv7.apk']) {
    for (const prefix of ['OpenRemote', 'RMA']) {
      const installer = calls.indexOf(`release upload ${tag} --clobber assets/${prefix}-Nightly-${suffix}`)
      assert.ok(installer !== -1 && installer < release, calls.join('\n'))
    }
  }
  assert.ok(calls.some((call) => call.startsWith(`api --method POST ${repo}/git/refs `)))
  assert.ok(fields.includes('branch=nightly-feed'))
  assert.deepEqual(feed, { version, signature: 'rebuilt' })
  assert.ok(!calls.some((call) => /^release \S+ nightly(?: |$)|refs\/tags\/nightly(?: |$)/.test(call)))
})

test('a rerun uses the manifest already attached to the immutable release, not the rebuilt one', { skip: !bash }, (t) => {
  const { calls, fields, feed } = publish(t, { previous: '0.6.11-nightly.202612062115', dated: 'false' })
  assert.ok(calls.some((call) => call.startsWith(`release download ${tag} `)))
  assert.ok(!calls.some((call) => /^release (upload|edit) /.test(call)))
  assert.ok(fields.includes('sha=previous-feed-sha'))
  assert.deepEqual(feed, { version, signature: 'published' })
})

test('an older or already-promoted run does not overwrite the feed', { skip: !bash }, (t) => {
  for (const previous of [
    version,
    '0.6.11-nightly.202612072232',
    '0.6.12-nightly.202612062115',
    '0.6.10-nightly.202612072232',
  ]) {
    const { fields } = publish(t, { previous, dated: 'false' })
    assert.deepEqual(fields, [], `should leave ${previous} in place`)
  }
})

test('a newer stable-mirror nightly advances an older feed', { skip: !bash }, (t) => {
  const { fields, feed } = publish(t, { previous: '0.6.10-nightly.202612062115', dated: 'false' })
  assert.ok(fields.includes('sha=previous-feed-sha'))
  assert.deepEqual(feed, { version, signature: 'published' })
})

test('an interrupted manifest upload leaves the draft private and the feed untouched', { skip: !bash }, (t) => {
  const { calls } = publish(t, { dated: 'true', badUpload: 'latest.json' })
  assert.equal(calls.filter((call) => call === `release upload ${tag} --clobber latest.json`).length, 4)
  assert.ok(!calls.some((call) => /^release edit |^api /.test(call)))
})
