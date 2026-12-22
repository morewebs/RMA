import assert from 'node:assert/strict'
import { test } from 'node:test'
import { viewOnOpen } from './opening.js'

const view = (over) => viewOnOpen({ opening: 'overview', dragging: false, holding: false, ...over })

test('a waiting request comes before a file left on the island', () => {
  assert.equal(view({ opening: 'request', holding: true }), 'request')
  assert.equal(view({ holding: true }), 'drop')
  assert.equal(view({}), 'overview')
})

test('a file being dragged over the island has the drop card, request or not', () => {
  assert.equal(view({ opening: 'request', dragging: true }), 'drop')
})
