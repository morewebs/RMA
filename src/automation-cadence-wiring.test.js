// The rule editor's cadence picker, wired: a time on its days or an interval,
// never both, and the trigger body is built by the one helper the vocabulary tests.
// Source text, like the repo's other wiring checks.

import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

const read = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')

test('the rule editor offers a cadence beside the daily time', () => {
  const form = read('AutomationForm.jsx')
  assert.match(form, /\{ id: 'daily', name: 'Every day' \}/)
  assert.match(form, /\{ id: '30', name: 'Every 30 minutes' \}/)
  assert.match(form, /items=\{cadenceOptions\}/)
  assert.match(form, /picker\?\.kind === 'cadence'/)
})

test('the rule body is built by the cadence helper', () => {
  const form = read('AutomationForm.jsx')
  assert.match(form, /scheduleTrigger\(cadence, time\.trim\(\), days\)/)
})

test('the days of a weekly rule are toggles, and one of them has to be on', () => {
  const form = read('AutomationForm.jsx')
  assert.match(form, /\{ id: 'weekdays', name: 'Every weekday' \}/)
  assert.match(form, /\{ id: 'weekly', name: 'Weekly' \}/)
  assert.match(form, /<MotionFold open=\{kind === 'schedule' && cadence === 'weekly'\}>/)
  assert.match(form, /aria-pressed=\{days\.includes\(day\)\}/)
  assert.match(form, /\(cadence !== 'weekly' \|\| days\.length > 0\)/)
})

test('a description with no schedule to use leaves the choice open and says why', () => {
  const form = read('AutomationForm.jsx')
  assert.match(form, /\?\? 'Choose a schedule'/)
  assert.match(form, /cadence === null \? 'Choose a schedule\.'/)
  assert.match(form, /notes\.map\(\(note\) => <p key=\{note\}>\{note\}<\/p>\)/)
})

test('Permission is in the main form with what happens when nobody is there', () => {
  const form = read('AutomationForm.jsx')
  assert.ok(form.indexOf('id="af-permission-title"') < form.indexOf('className="af-advanced"'))
  assert.equal(form.split("openPicker('permission')").length, 2)
  assert.match(form, /unattendedLine\(currentHarness\.permission_modes, permission, defaultPermission, appName\)/)
})
