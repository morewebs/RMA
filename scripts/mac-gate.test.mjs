import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

import { verdict, WAIT_MINUTES } from './mac-gate.mjs'

const late = WAIT_MINUTES * 60_000
const job = (status, conclusion = null, runner_name = '') => ({ status, conclusion, runner_name })
const queued = job('queued')
const running = job('in_progress', null, 'GitHub Actions 7')
const passed = job('completed', 'success', 'GitHub Actions 7')
const broke = job('completed', 'failure', 'GitHub Actions 7')
const dropped = job('completed', 'cancelled')
const skipped = job('completed', 'skipped')

test('no Mac in time, or a job GitHub dropped, is no Mac and not a failure', () => {
  assert.equal(verdict([queued], 0), 'wait')
  assert.equal(verdict([queued], late), 'no-mac')
  assert.equal(verdict([queued, skipped], late), 'no-mac')
  assert.equal(verdict([dropped], 0), 'no-mac')
  assert.equal(verdict([], late), 'no-mac')
})

test('a Mac that came is heard out, however long it takes', () => {
  assert.equal(verdict([running], late * 10), 'wait')
  assert.equal(verdict([running, queued], late), 'wait')
  assert.equal(verdict([running, dropped], late), 'wait')
  assert.equal(verdict([passed, skipped], late), 'passed')
  assert.equal(verdict([passed, queued], late), 'no-mac')
})

test('a failure on a Mac stays a failure', () => {
  assert.equal(verdict([broke], 0), 'failed')
  assert.equal(verdict([broke, dropped], late), 'failed')
  // Stopped by hand after it had started.
  assert.equal(verdict([job('completed', 'cancelled', 'GitHub Actions 7')], 0), 'failed')
  // A workflow that could not start at all.
  assert.equal(verdict([job('completed', 'startup_failure')], 0), 'failed')
})

test('only mac.yml and apple.yml ask GitHub for a Mac', () => {
  const read = (name) => readFileSync(new URL(`../.github/workflows/${name}.yml`, import.meta.url), 'utf8').replace(/\r\n/g, '\n')
  for (const name of ['ci', 'release', 'play']) {
    assert.doesNotMatch(read(name), /runs-on: macos/, `${name} would fail when no Mac comes`)
  }
  for (const name of ['ci', 'release']) assert.match(read(name), /run: node scripts\/mac-gate\.mjs\n/, name)
  assert.match(read('apple'), /\n {4}name: no mac\n/)
  assert.match(read('apple'), /run: node scripts\/mac-gate\.mjs --own\n/)
  const mac = read('mac')
  assert.match(mac, /\n {2}checks:\n/)
  assert.match(mac, /\n {2}build:\n/)
  assert.match(mac, /tags: \['v\*'\]/)
})
