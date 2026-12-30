// `rma-cli` ships beside the daemon in the desktop app, because the daemon
// tells chats to run it. Every place that stages the one has to stage the
// other: the bundler stops at a sidecar that is not there.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), 'utf8').replaceAll('\r\n', '\n')
const externalBin = (path) => JSON.parse(read(path)).bundle.externalBin

test('the desktop app carries the daemon and rma-cli, the phones neither', () => {
  assert.deepEqual(externalBin('src-tauri/tauri.conf.json'), ['binaries/openremote-daemon', 'binaries/rma-cli'])
  assert.deepEqual(externalBin('src-tauri/tauri.android.conf.json'), [])
  assert.deepEqual(externalBin('src-tauri/tauri.ios.conf.json'), [])
})

test('the sync script builds and stages both', () => {
  const script = read('scripts/sync-daemon.mjs')
  assert.match(script, /names = \['openremote-daemon', 'rma-cli'\]/)
  assert.match(script, /'-p', 'openremote-daemon', '-p', 'openremote-cli'/)
})

test('every workflow placeholder of the daemon has one of rma-cli', () => {
  let seen = 0
  for (const name of ['ci', 'mac', 'play', 'release']) {
    for (const line of read(`.github/workflows/${name}.yml`).split('\n')) {
      if (!/\btouch\b.*binaries\/openremote-daemon-/.test(line)) continue
      seen += 1
      assert.match(line, /binaries\/rma-cli-\$triple/, `${name}.yml: ${line.trim()}`)
    }
  }
  assert.ok(seen >= 6, `only ${seen} placeholders found`)
})

test('the Mac app gets the universal rma-cli before it is bundled, and the release keeps its own', () => {
  const mac = read('.github/workflows/mac.yml')
  const staged = mac.indexOf('cp rma-cli-macos-universal src-tauri/binaries/rma-cli-universal-apple-darwin')
  assert.ok(staged > mac.indexOf('lipo -create -output rma-cli-macos-universal'))
  assert.ok(staged < mac.indexOf('npx tauri build --target universal-apple-darwin'))
  assert.match(mac, /shasum -a 256 rma-cli-macos-universal/)
  assert.match(read('scripts/apple/mac-build.sh'), /for name in openremote-daemon rma-cli; do\n\s+lipo -create/)
})
