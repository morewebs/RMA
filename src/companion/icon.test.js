import assert from 'node:assert/strict'
import test from 'node:test'
import { fakeContext } from './fake-context.js'
import { drawLookIcon, ICON_BODY } from './icon.js'

test('a tile draws its companion centred, with room above for a tall hat', () => {
  const ctx = fakeContext()
  drawLookIcon({ getContext: () => ctx }, 40, null, 1)
  const [[shift], [x, y]] = ctx.calls.filter((c) => c.name === 'translate').map((c) => c.args)
  const width = 40 * ICON_BODY
  assert.equal(shift + x, 20)
  assert.equal(x, width / 2)
  const radius = width * 0.3
  assert.ok(y - radius >= 40 * 0.4, `headroom ${y - radius}`)
  assert.ok(y + radius * 1.2 <= 40, `floor ${y + radius * 1.2}`)
})
