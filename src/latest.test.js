import assert from 'node:assert/strict'
import test from 'node:test'
import { atLatest, isAway, jumpStart, newestWords, stillFollows } from './latest.js'

const at = (fromEnd) => ({ clientHeight: 600, scrollHeight: 5000, scrollTop: 5000 - 600 - fromEnd })

test('the way back shows only once the reader is well away from the end', () => {
  assert.equal(atLatest(at(0)), true)
  assert.equal(atLatest(at(32)), true)
  assert.equal(atLatest(at(33)), false)
  assert.equal(isAway(at(100)), false)
  assert.equal(isAway(at(161)), true)
})

test('text that arrives in one large piece is still followed, and scrolling up is not', () => {
  assert.equal(stillFollows(at(200), true, 4200), true)
  assert.equal(stillFollows(at(200), true, 4201), false)
  assert.equal(stillFollows(at(200), false, 4200), false)
  assert.equal(stillFollows(at(10), false, 4390), true)
})

test('only an agent writing something new counts as new text', () => {
  const said = [{ kind: 'message', role: 'user', text: 'Go' }, { kind: 'message', role: 'agent', text: 'Done.' }]
  assert.equal(newestWords(said), 'Done.')
  assert.equal(newestWords([{ kind: 'message', role: 'agent', text: 'Older' }, ...said]), 'Done.')
  assert.equal(newestWords([...said, { kind: 'message', role: 'user', text: 'More' }, { kind: 'message', role: 'note', text: 'Compacted' }]), 'Done.')
  assert.equal(newestWords([...said, { kind: 'stream', text: 'Working on ' }]), 'Working on')
  assert.equal(newestWords([]), '')
})

test('a far jump starts near the end, a near one from where the reader is', () => {
  assert.equal(jumpStart(at(400)), null)
  assert.equal(jumpStart(at(3000)), 5000 - 600 - 900)
})
