import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import { createNotifyBus } from '../notify/bus.js'
import { kindById } from '../notify/kinds.js'
import { createNotifyStore } from '../notify/prefs.js'
import { cueByName, resolveCueName } from '../sounds/cues.js'
import { createToastStore } from '../../toasts.js'
import { createFocusAnnouncer } from './announce.js'

const snapshot = (more = {}) => ({ phase: 'rest', notice: 'rest', noticeUntil: 9_000, noticeId: 3, ...more })

function world() {
  const cues = []
  const toasts = createToastStore({ setTimer: () => 0, clearTimer: () => {} })
  const bus = createNotifyBus({ store: createNotifyStore({ storage: null }), toasts, play: (name) => cues.push(name) })
  return { cues, toasts, announce: createFocusAnnouncer({ notify: bus.notify, now: () => 1_000 }) }
}

test('a new phase makes one card for eight seconds and one cue', () => {
  const { cues, toasts, announce } = world()
  announce(snapshot())
  announce(snapshot({ paused: true }))
  assert.deepEqual(toasts.read().map((card) => [card.title, card.duration]), [['Focus timer · Rest', 8000]])
  assert.deepEqual(cues, ['finish'])
  announce(snapshot({ phase: 'work', notice: 'work', noticeId: 4, noticeUntil: 9_500 }))
  assert.equal(toasts.read().at(-1).title, 'Focus timer · Work')
  assert.deepEqual(cues, ['finish', 'work'])
})

test('an idle timer, a stale notice and no state say nothing', () => {
  const { toasts, announce } = world()
  announce(null)
  announce({ phase: null, notice: null })
  announce(snapshot({ noticeUntil: 1_000 }))
  assert.equal(toasts.read().length, 0)
})

test('the kind and both cues have their switches in Settings', () => {
  assert.equal(kindById('focus').listed, true)
  for (const name of ['work', 'finish']) assert.equal(cueByName(resolveCueName(name)).listed, true, name)
})

test('the main window watches the shell and announces', () => {
  const source = readFileSync(new URL('../notify/NotifyWatcher.jsx', import.meta.url), 'utf8')
  assert.match(source, /watchFocus\(createFocusAnnouncer\(\{ notify \}\)\)/)
})
