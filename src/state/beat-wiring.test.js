// The beat's cadence and its death rule live in beat.js and are tested
// there with mocked timers. This reads the provider for the two things a
// unit test of the policy cannot see: that the sidebar poll is that loop
// rather than a bare interval, and that the waiting screen's retry asks
// through it instead of starting a second one.

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'

const source = readFileSync(new URL('./console.jsx', import.meta.url), 'utf8')

test('the sidebar poll is the beat loop, and a retry asks through it', () => {
  assert.match(source, /createBeatLoop\(\{/)
  assert.match(source, /beatLoopRef\.current = beat/)
  assert.match(source, /retryDaemon[\s\S]{0,400}beatLoopRef\.current\?\.kick\(\)/)
  // The only remaining interval asks for a sidecar that is not up yet.
  // Sign-in reads sequentially in its own relay.
  assert.equal(
    (source.match(/setInterval\(/g) ?? []).length,
    1,
    'an extra interval means the poll grew a bare timer again',
  )
})

test('a beat carries capabilities, so a harness installed later appears', () => {
  // The beat's call set is what makes an install, a removal or a sign-in
  // show up without a restart; without capabilities in it, the harness rows
  // keep whatever the boot read.
  const beat = source.slice(source.indexOf('createBeatLoop({'))
  assert.match(beat, /api\.capabilities\(\)/)
})

test('the workspace stream is wired through beat.js, where its reopen is tested', () => {
  // A stream that reopens after a daemon restart must catch up at once; the
  // rule is attachWorkspaceStream's, so the provider must not wire its own.
  assert.match(source, /attachWorkspaceStream\(beat, api, \{/)
  assert.doesNotMatch(source, /api\.workspaceStream\(\{/)
  // A model list that arrives late reaches an open screen this way.
  assert.match(source, /kinds\.includes\('connections'\)[^\n]*connectionsChanged\(\)/)
})

test('a beat that read the same chats keeps the list it had', () => {
  // A new array every beat re-rendered the whole app and rebuilt every chat
  // record, twice per beat, for a list that had not changed.
  const beat = source.slice(source.indexOf('createBeatLoop({'))
  assert.match(beat, /setSessions\(\(current\) => \{\s*const next = withLate\(list \?\? \[\], current, [^\n]*\n\s*return samePayload\(current, next\) \? current : next/)
})

test('the beat knows when the boot last read the lists', () => {
  // The first stream open catches up; straight after the boot's own reads
  // that is the same lists again, so the loop is told when they answered.
  assert.match(source, /bootAnsweredAt\.current = Date\.now\(\)\s*\/\/ The beat can take over/)
  assert.match(source.slice(source.indexOf('createBeatLoop({')), /answeredAt: bootAnsweredAt\.current/)
})
