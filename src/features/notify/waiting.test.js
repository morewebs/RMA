import assert from 'node:assert/strict'
import test from 'node:test'
import { visibleRequests, waitingElsewhere } from './waiting.js'

const asks = (id, since, more = {}) => ({ id, status: 'waiting', updated_at: since, attention: { id: `d-${id}`, kind: 'approval', since }, ...more })

test('the chats that wait where nobody can see them, longest first', () => {
  const sessions = [asks('late', 30), asks('early', 10), asks('shown', 5), asks('inSidebar', 6), { id: 'calm', status: 'idle', attention: null }]
  const rows = waitingElsewhere({ sessions, chats: {} }, { visible: ['shown'], inSidebar: ['inSidebar'] })
  assert.deepEqual(rows.map((row) => row.id), ['early', 'late'])
})

test('an archived chat and one on a computer that is away are not counted', () => {
  const sessions = [asks('old', 1), asks('away', 2, { executor: 'laptop' })]
  const rows = waitingElsewhere({ sessions, chats: {}, archived: new Set(['old']), devices: [{ id: 'laptop', online: false }], thisDevice: 'desk' })
  assert.deepEqual(rows, [])
})

test('the sidebar tells the title bar only when what it shows changes', () => {
  let heard = 0
  const off = visibleRequests.subscribe(() => { heard += 1 })
  visibleRequests.set(['a'])
  visibleRequests.set(['a'])
  assert.equal(heard, 1)
  assert.deepEqual(visibleRequests.read(), ['a'])
  visibleRequests.set([])
  off()
  assert.equal(heard, 2)
})
