import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'

// A checkout on Windows can have CRLF line ends.
const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), 'utf8').replaceAll('\r\n', '\n')
const { bundle } = JSON.parse(read('src-tauri/tauri.linux.conf.json'))

test('the Linux package takes the place of the one from before the rename', () => {
  // Both packages own the same icons and programs, so without these the
  // install stops until the user removes the old one by hand.
  for (const field of ['provides', 'conflicts', 'replaces']) {
    assert.deepEqual(bundle.linux.deb[field], ['open-remote'], field)
  }
})

test('the Linux package says which systems it runs on, and is built on the oldest', () => {
  assert.ok(bundle.linux.deb.depends.includes('libc6 (>= 2.35)'))
  // Ubuntu 22.04 has glibc 2.35. A newer runner links a newer glibc, and the
  // app then doesn't start where the package says it does.
  const release = read('.github/workflows/release.yml')
  assert.match(release, /\n {2}linux:\n {4}needs: release\n(?: {4}#.*\n)* {4}runs-on: ubuntu-22\.04\n/)
  assert.match(release, /node scripts\/linux-smoke\.mjs \/usr\/bin\/openremote-ui-desktop /, 'and is used before it is published')
  const ci = read('.github/workflows/ci.yml')
  assert.match(ci, /runs-on: \$\{\{ matrix\.os == 'ubuntu-latest' && 'ubuntu-22\.04' \|\| matrix\.os \}\}/)
})
