// Stopping one harness's chats, wired: the row only where a harness can
// actually be stopped, the page's two levels, the shared stop loop, and the
// safe answer first. The rules live in stop-harness.test.js; this pins the
// parts only a source read can show.

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'

const source = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')

test('the palette offers the harness page only when a harness can stop', () => {
  const palette = source('CommandPalette.jsx')
  assert.match(palette, /harnessStops,/)
  assert.match(palette, /const harnessRows = harnessStops\(sessions \?\? \[\], stopScope\)/)
  assert.match(palette, /const harnessRow = harnessRows\.length/)
  assert.match(palette, /name: HARNESS_STOP_NAME/)
  assert.match(palette, /sub: harnessStopSub\(harnessRows\)/)
  assert.match(palette, /run: \{ stopHarnessPage: true \}/)
})

test('the page lists harnesses, asks once, and keeps the safe answer first', () => {
  const palette = source('CommandPalette.jsx')
  assert.match(palette, /if \(page === 'stop-harness'\)/)
  // The pick: one row per harness the rule offers, with its own mark and count.
  assert.match(palette, /everything\.harnessRows\.map\(\(row\) => \(\{/)
  assert.match(palette, /sub: runningLabel\(row\.count\)/)
  assert.match(palette, /<HarnessMark harness=\{row\.id\} size=\{15\} \/>/)
  assert.match(palette, /run: \{ harnessPick: row\.id \}/)
  // The confirm: the harness and its count, named by the rules.
  assert.match(palette, /harnessQuestion\(harnessNameNow, harnessPlan\.stoppable\.length\)/)
  assert.match(palette, /harnessStopping\(harnessNameNow, harnessPlan\.stoppable\.length\)/)
  // Safe answer first, the same way stop-everything orders its two.
  const keep = palette.indexOf("name: 'Keep them running', run: { harnessKeep: true }")
  const stop = palette.indexOf("name: 'Stop them', run: { harnessGo: true }")
  assert.ok(keep > 0 && stop > keep, 'cancel comes before stop')
})

test('it reuses the stop rules: one team stop, their names, their aside', () => {
  const palette = source('CommandPalette.jsx')
  // One way to stop, shared by both commands: each team from its root.
  assert.equal((palette.match(/stopChat\(/g) ?? []).length, 0, 'no per-chat loop')
  assert.equal((palette.match(/await runStop\(/g) ?? []).length, 2, 'stop-all and the harness page')
  assert.match(palette, /const counts = await runStop\(plan, stopTree\)/)
  // The harness's plan is the same stop rules over the whole list, with that
  // harness's chats as the work to stop, and another app's workers under
  // them said before the press.
  assert.match(palette, /harnessTargets\(sessions \?\? \[\], r\.harnessPick, stopScope\)/)
  assert.match(palette, /harnessOthersAside\(harnessPlan\.others, harnessPlan\.stoppable\.length\)/)
  // Their sentences, not copies of them.
  assert.match(palette, /elsewhereAside\(harnessPlan\.elsewhere\.length\)/)
  assert.match(palette, /unreachableAside\(harnessPlan\.unreachable\.length, namesOf\(harnessPlan\.unreachable\)\)/)
  assert.match(palette, /namedChats\(harnessPlan\.stoppable\)/)
  assert.match(palette, /harnessSummary\(\{ name, \.\.\.counts, elsewhere: plan\.elsewhere\.length, unreachable: plan\.unreachable\.length, unreachableOn: namesOf\(plan\.unreachable\) \}\)/)
})

test('the page is two levels deep, and the keys walk back one level', () => {
  const palette = source('CommandPalette.jsx')
  assert.match(palette, /const pageBack = \(\) => \{/)
  assert.match(palette, /if \(page === 'stop-harness' && harnessStopId\) \{/)
  assert.match(palette, /if \(page\) pageBack\(\)/)
  // Esc and Backspace both call it, and the definition is the third mention.
  assert.equal((palette.match(/pageBack/g) ?? []).length, 3, 'defined once, used twice')
  // Keep them running returns to the harness list, not out of the palette.
  assert.match(palette, /if \(r\.harnessKeep\) \{/)
})

test('the empty case says so on the page instead of showing an empty group', () => {
  const palette = source('CommandPalette.jsx')
  // The scope line is about this computer, so a console that runs no chats
  // does not say it.
  assert.match(palette, /!stopsEverywhere && <p className="kb-stop-aside">\{HARNESS_PICK_LINE\}<\/p>/)
  assert.match(palette, /stopsEverywhere \? HARNESS_EMPTY_LINE_EVERYWHERE : HARNESS_EMPTY_LINE/)
  assert.match(palette, /flat\.length === 0 && page !== 'stop-all' && page !== 'stop-harness'/)
})

test('every row the palette had is still offered', () => {
  // Six rows and pages now share this list; a merge must not drop one.
  const palette = source('CommandPalette.jsx')
  for (const name of [
    "name: 'Stop all running chats'",
    'name: HARNESS_STOP_NAME',
    "name: 'Race a prompt across apps'",
    "name: 'Since your last look'",
    "name: 'Changes in this chat'",
    "name: 'Make an automation from this chat'",
  ]) {
    assert.ok(palette.includes(name), `${name} is still offered`)
  }
  const list = palette.slice(palette.indexOf('actions: ['), palette.indexOf('chats: chatRows'))
  for (const group of ['stopRow', 'harnessRow', 'raceRow', 'sinceRow', 'review', 'jobRow']) {
    assert.match(list, new RegExp(`\\.\\.\\.${group}\\b`), `${group} is spread into the list`)
  }
  // The stop lane's pin: stopTree stays last in the console call.
  assert.match(palette, /stopTree \} = useConsole\(\)/)
})
