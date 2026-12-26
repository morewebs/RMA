import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { effortChoice, effortIndexFromRatio, effortPanelLabel, nextEffortIndex, typedEffort } from './effort-picker.js'

const TIERS = ['low', 'medium', 'high']

test('an unset effort reads as the App default in the panel, not as its first tier', () => {
  assert.equal(effortPanelLabel(TIERS, -1), 'App default')
  assert.equal(effortPanelLabel(TIERS, 0), 'low')
  assert.equal(effortPanelLabel(TIERS, 2), 'high')
})

test('choosing the first tier from an unset effort commits it', () => {
  assert.equal(effortChoice(TIERS, 0, -1), 'low')
  assert.equal(effortChoice(TIERS, 1, -1), 'medium')
})

test('choosing the tier already chosen commits nothing', () => {
  assert.equal(effortChoice(TIERS, 1, 1), null)
  assert.equal(effortChoice(TIERS, 7, 1), null)
})

test('from an unset effort, the arrows land on the first stop and End on the last', () => {
  assert.equal(nextEffortIndex(-1, 'ArrowRight', 3), 0)
  assert.equal(nextEffortIndex(-1, 'ArrowLeft', 3), 0)
  assert.equal(nextEffortIndex(-1, 'Home', 3), 0)
  assert.equal(nextEffortIndex(-1, 'End', 3), 2)
})

test('the effort panel shows an unset effort as unset and opens below like the other pickers', () => {
  const panel = readFileSync(new URL('./EffortPicker.jsx', import.meta.url), 'utf8')
  assert.doesNotMatch(panel, /Math\.max\(0, tiers\.indexOf\(value\)\)/)
  assert.match(panel, /effortPanelLabel\(/)
  assert.match(panel, /effortChoice\(/)
  assert.match(panel, /data-unset=/)
  assert.doesNotMatch(panel, /prefer: 'above'/)
  const css = readFileSync(new URL('./effort-panel.css', import.meta.url), 'utf8')
  assert.doesNotMatch(css, /text-transform: capitalize/, 'the panel spells a tier as the App does, like the trigger')
})

test('effortIndexFromRatio snaps cleanly across 2-6 tier scales', () => {
  assert.equal(effortIndexFromRatio(0, 6), 0)
  assert.equal(effortIndexFromRatio(0.2, 6), 1)
  assert.equal(effortIndexFromRatio(0.5, 5), 2)
  assert.equal(effortIndexFromRatio(1, 6), 5)
  assert.equal(effortIndexFromRatio(-0.5, 4), 0)
  assert.equal(effortIndexFromRatio(1.5, 4), 3)
  assert.equal(effortIndexFromRatio(0.5, 1), 0)
})

test('nextEffortIndex handles arrows, Home, and End', () => {
  assert.equal(nextEffortIndex(0, 'ArrowRight', 5), 1)
  assert.equal(nextEffortIndex(4, 'ArrowRight', 5), 4)
  assert.equal(nextEffortIndex(2, 'ArrowLeft', 5), 1)
  assert.equal(nextEffortIndex(0, 'ArrowLeft', 5), 0)
  assert.equal(nextEffortIndex(3, 'Home', 5), 0)
  assert.equal(nextEffortIndex(1, 'End', 5), 4)
  assert.equal(nextEffortIndex(1, 'Enter', 5), null)
})

test('the effort menu uses a native stepped control and keeps the model and fast actions', () => {
  const panel = readFileSync(new URL('./EffortPicker.jsx', import.meta.url), 'utf8')
  assert.match(panel, /type="range"/)
  assert.match(panel, /step=\{1\}/)
  assert.match(panel, /aria-valuetext=\{tier\}/)
  assert.match(panel, /setPointerCapture/)
  assert.match(panel, /onPointerUp=\{\(event\) => finishPointer\(event\)\}/)
  assert.match(panel, /fitTriggerPicker/)
  assert.match(panel, /onClick=\{onPickModel\}/)
  assert.match(panel, /aria-pressed=\{fast\}/)
})

test('a typed effort is one the model has, or the message says why not', () => {
  assert.equal(typedEffort('High', TIERS, 'Opus'), 'high')
  assert.throws(() => typedEffort('extreme', TIERS, 'Opus'), /^Error: Opus has no effort called extreme\.$/)
  assert.throws(() => typedEffort('high', [], 'Default model'), /Default model has no effort to set\. Pick another model first\./)
  assert.throws(() => typedEffort(undefined, ['low', 'high'], 'Opus'), /Say which effort: \/effort low, \/effort high\./)
  assert.throws(() => typedEffort('high', undefined), /This model has no effort to set/)
})

test('/effort is offered only where there is one to pick', () => {
  const menus = readFileSync(new URL('./useComposerMenus.jsx', import.meta.url), 'utf8')
  assert.match(menus, /word !== 'effort' \|\| Boolean\(panel\?\.effort\?\.tiers\?\.length\)/)
})
