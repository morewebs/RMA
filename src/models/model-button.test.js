import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { modelButtonName } from './model-button.js'

test('the model button says the model and its effort in one name', () => {
  assert.equal(modelButtonName({ model: 'GPT-5.5', tiers: ['low', 'medium'], effort: 'medium' }), 'Model: GPT-5.5, effort: medium')
  assert.equal(modelButtonName({ model: 'GPT-5.5', tiers: ['low', 'medium'], effort: null }), 'Model: GPT-5.5, effort: App default')
  assert.equal(modelButtonName({ model: 'GPT-5.5', tiers: ['low'], effort: 'low', fast: true }), 'Model: GPT-5.5, effort: low, fast mode')
})

test('a model without efforts is only its name', () => {
  assert.equal(modelButtonName({ model: 'Sonnet 5.6' }), 'Model: Sonnet 5.6')
  assert.equal(modelButtonName({ model: 'Sonnet 5.6', tiers: [], effort: 'high' }), 'Model: Sonnet 5.6')
})

test('every message box has the one control, and its keys stay out of the list', () => {
  const read = (file) => readFileSync(new URL(file, import.meta.url), 'utf8')
  for (const file of ['../NewChat.jsx', '../ChatView.jsx', '../BotRun.jsx']) assert.match(read(file), /<ModelButton/, file)
  assert.match(read('./ModelPicker.jsx'), /controls=\{effort \|\| fast \?/)
  assert.match(read('../PickerMenu.jsx'), /if \(e\.target\.closest\?\.\('\.nc-controls'\)\) return/)
})
