import assert from 'node:assert/strict'
import test from 'node:test'
import { choices, headerText, parseChoice, wornId } from './state.js'

const has = (id) => id === 'cap'
const nameOf = (id) => ({ cap: 'Cap', 'winter-hat': 'Winter hat' })[id] ?? id
const december = new Date(2026, 11, 22)

test('unknown, missing and gone choices read as Auto', () => {
  assert.equal(parseChoice(undefined, has), 'auto')
  assert.equal(parseChoice('crown', has), 'auto')
  assert.equal(parseChoice('look:gone', has), 'auto')
  assert.equal(parseChoice('look:cap', has), 'look:cap')
  assert.equal(parseChoice('none', has), 'none')
  assert.deepEqual(choices(['cap']), ['auto', 'none', 'look:cap'])
  assert.equal(wornId('auto', december), 'winter-hat')
  assert.equal(wornId('none', december), null)
})

test('the header names the hovered tile, else the choice', () => {
  const text = (choice, hovered) => headerText({ choice, hovered, date: december, nameOf })
  assert.equal(text('auto'), 'Auto · Winter hat')
  assert.equal(text('look:cap'), 'Cap')
  assert.equal(text('look:cap', 'none'), 'None')
  assert.equal(text('look:cap', 'auto'), 'Auto · follows the seasons (now: Winter hat)')
  assert.equal(headerText({ choice: 'auto', date: new Date(2026, 2, 1), nameOf }), 'Auto · None')
})
