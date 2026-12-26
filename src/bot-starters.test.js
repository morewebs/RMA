import assert from 'node:assert/strict'
import test from 'node:test'
import { STARTER_TEMPLATES } from './bots.js'
import { startersFor } from './bot-starters.js'

test('every template has its own three starters, and any other bot has three too', () => {
  const any = startersFor('my-own-bot')
  assert.equal(any.length, 3)
  for (const { id } of STARTER_TEMPLATES) {
    const starters = startersFor(id)
    assert.equal(starters.length, 3, id)
    assert.notDeepEqual(starters, any, id)
    assert.equal(startersFor(`${id}-2`), starters)
  }
})
