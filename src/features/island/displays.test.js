import assert from 'node:assert/strict'
import { test } from 'node:test'
import { shownDisplay } from './displays.js'

const list = [{ key: 'at:0,0|A|1x1', chosen: false }, { key: 'at:1,0|B|1x1', chosen: true }]

test('a rearranged display is still the one shown, not a lost one', () => {
  assert.deepEqual(shownDisplay('at:0,0|A|1x1', list), { id: 'at:0,0|A|1x1', gone: false })
  assert.deepEqual(shownDisplay('at:9,9|B|1x1', list), { id: 'at:1,0|B|1x1', gone: false })
})

test('only a display missing from a list that was read is called not connected', () => {
  const none = list.map((d) => ({ ...d, chosen: false }))
  assert.deepEqual(shownDisplay('at:9,9|C|1x1', none), { id: 'at:9,9|C|1x1', gone: true })
  assert.deepEqual(shownDisplay('at:9,9|C|1x1', null), { id: 'at:9,9|C|1x1', gone: false })
  assert.deepEqual(shownDisplay('primary', none), { id: 'primary', gone: false })
})
