import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { readdirSync, readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'

// The capability guard runs in verify; these keep it, and the shell feature
// block contract it enforces, under npm test as well.
const here = dirname(fileURLToPath(import.meta.url))
const root = join(here, '..')
const script = join(here, 'check-tab-acl.mjs')
const run = (...args) => spawnSync(process.execPath, [script, ...args], { encoding: 'utf8' })

test('the tree passes the capability guard', () => {
  const result = run()
  assert.equal(result.status, 0, result.stderr)
  assert.match(result.stdout, /shell feature\(s\) granted once and registered/)
})

test('the guard proves it fails when it should, the shell feature rules included', () => {
  const result = run('--self-test')
  assert.equal(result.status, 0, `${result.stdout}\n${result.stderr}`)
  assert.match(result.stdout, /the fixture features \(desktop, mobile, all\) pass/)
  assert.match(result.stdout, /a feature command granted again by the console's file turns it red/)
  assert.match(result.stdout, /a feature command missing from its handler block turns it red/)
})

test('both handler lists keep a feature commands block for features to append to', () => {
  for (const file of ['src-tauri/src/desktop.rs', 'src-tauri/src/mobile.rs']) {
    const source = readFileSync(join(root, file), 'utf8')
    const start = source.indexOf('// ---- feature commands ----')
    const end = source.indexOf('// ---- end feature commands ----')
    assert.ok(start !== -1 && end > start, `${file} has the block`)
    assert.ok(source.lastIndexOf('generate_handler![', start) !== -1, `${file}: the block is inside generate_handler!`)
  }
})

test('every shell feature fixture has its capability beside it', () => {
  const fixtures = join(here, 'fixtures', 'shell-features')
  const ids = readdirSync(join(fixtures, 'features')).map((name) => name.replace(/\.json$/, ''))
  const caps = readdirSync(join(fixtures, 'capabilities'))
  assert.deepEqual(caps.sort(), ids.map((id) => `feature-${id}.json`).sort())
})
