// Race's wiring, read off the three files that have to agree: the palette offers
// the row and says why when there is no room, the shell mounts the modal and
// applies race.js's plan to the layout it owns, and the modal cannot be started
// twice. The rules themselves are pinned in race.test.js; this is the wiring.

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'

const read = (name) => readFileSync(new URL(`./${name}`, import.meta.url), 'utf8')
const palette = read('CommandPalette.jsx')
const app = read('App.jsx')
const modal = read('RaceModal.jsx')

test('the palette offers the race and says why when there is no room', () => {
  assert.ok(
    palette.includes("name: 'Race a prompt across apps'"),
    'Ctrl+K has the action',
  )
  assert.ok(palette.includes('run: { race: true }'), 'and it is its own kind of row')
  assert.ok(palette.includes('else if (r.race) onRace?.()'), 'choosing it asks the shell to open the modal')
  assert.ok(palette.includes("sub: 'No free pane'"), 'a window with no room says so in the row')
})

test('the shell mounts the modal and lays the chats out through the plan', () => {
  assert.ok(app.includes('<RaceModal'), 'the modal is mounted by the shell')
  assert.ok(app.includes('free={freePanes(layout)}'), 'with the real pane count')
  assert.ok(app.includes('focusChat={focusedChatId}'), 'and the chat in focus, whose folder the race starts in')
  assert.ok(
    app.includes('raceLayout(layout, ids)'),
    'and the layout comes from race.js, not from a second split implementation',
  )
})

test('the modal cannot be started twice, and closes through the family hook', () => {
  assert.ok(modal.includes('useDialog(panelRef'), 'the dialog plumbing is the shared one')
  assert.ok(modal.includes('if (run || !plan.canStart) return'), 'a second press does nothing')
  assert.ok(
    modal.includes('disabled={run != null || !plan.canStart}'),
    'and Start is off once the race has begun',
  )
  assert.ok(modal.includes('useBack(!busy, leave)'), 'Escape cannot abandon a start in flight')
  assert.ok(modal.includes('role="status"'), 'the line under the Apps is announced')
})

test("a race beside another machine's chat runs on that machine", () => {
  assert.match(modal, /deviceId: placeRef\.current\?\.machine \?\? null/, 'each chat is made there')
  assert.match(modal, /capabilitiesFor\(machine\)/, 'from the Apps it has')
  assert.match(modal, /apiFor\(placeRef\.current\?\.machine \?\? null\)\.receipt\(id\)/, 'and a late chat is asked after there')
})

test('a partial failure offers each App that did not start a retry of its own', () => {
  // A race that lost one App of three has two panes open: Start cannot race
  // the one that is left (a race of one is refused), so the dialog must not
  // promise it. Each App that did not start has its own retry instead.
  assert.ok(!modal.includes('Press Start to retry'), 'no sentence points at a Start that is off')
  assert.ok(modal.includes('retryOne(racer)'), 'a failed App is retried on its own row')
  assert.ok(modal.includes('runRace('), 'the Apps start together, through race.js')
})

test('a race in progress can be cancelled', () => {
  assert.ok(modal.includes('onClick={cancel}'), 'the dialog has a way out while chats are starting')
  assert.ok(modal.includes('cancelled: () => cancelledRef.current'), 'and a chat that comes up after it is called off is told so')
})

test('every way out of the dialog asks after a create that never answered', () => {
  // Its chat can come up after the dialog is gone, without the prompt; the
  // rules are race.js's, this pins that each way out goes through them.
  // (A race where every App started closes through the shell: nothing is late.)
  assert.equal((modal.match(/(?<![.\w])onClose\(\)/g) ?? []).length, 1, 'only leave() closes the dialog itself')
  assert.ok(modal.includes('if (late) putAwayLate(late)'))
  assert.ok(modal.includes('onClick={leave}'), 'the close button')
  assert.ok(/e\.target === e\.currentTarget && !busy\) leave\(\)/.test(modal), 'the backdrop')
  assert.ok(modal.includes('if (cancelledRef.current && err?.requestId) putAwayLate(err.requestId)'), 'and a create that fails after Cancel')
})
