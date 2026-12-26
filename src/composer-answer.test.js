import assert from 'node:assert/strict'
import test from 'node:test'
import { acceptsText, answerLine, answerWith, hasPicks } from './composer-answer.js'

const options = [{ id: 'sqlite', label: 'SQLite' }, { id: 'postgres', label: 'Postgres' }]
const one = { text: 'Which storage?', options, multiple: false, other: true, textOnly: false }
const many = { text: 'What should run?', options: [{ id: 'lint', label: 'Lint' }, { id: 'tests', label: 'Tests' }], multiple: true, other: true, textOnly: false }
const model = (fields, more = {}) => ({ fields, structured: true, typed: true, canReplyWithText: false, ...more })
const blank = { selected: [], other: false, text: '' }

test('a message alone is the answer', () => {
  const free = model([one, many], { canReplyWithText: true })
  assert.deepEqual(answerWith(free, undefined, ' Use files. '), { reply: { kind: 'text', text: 'Use files.' } })
  assert.deepEqual(answerWith(model([one]), undefined, 'Use files.'), { answers: [['Use files.']] })
  assert.equal(answerWith(free, undefined, '   '), null)
})

test('what is already picked goes with the message', () => {
  const picked = { step: 0, values: [{ ...blank, selected: [0] }] }
  assert.deepEqual(answerWith(model([one]), picked, 'Keep backups.'), { answers: [['SQLite\n\nKeep backups.']] },
    'a question that takes one answer gets the pick and the words as that one')
  assert.deepEqual(answerWith(model([many]), { step: 0, values: [{ ...blank, selected: [0, 1] }] }, 'And the build.'),
    { answers: [['lint', 'tests', 'And the build.']] })
  const partly = { step: 0, values: [{ ...blank, selected: [1] }, blank] }
  assert.deepEqual(answerWith(model([one, many], { canReplyWithText: true }), partly, 'You choose the rest.'),
    { reply: { kind: 'text', text: 'Which storage?\nPostgres\n\nYou choose the rest.' } })
})

test('an App that takes its answers together gets them when the last one is in', () => {
  const both = model([one, many])
  const first = answerWith(both, undefined, 'Use files.')
  assert.deepEqual(first, { draft: { step: 1, values: [{ selected: [], other: true, text: 'Use files.' }, blank] } })
  assert.deepEqual(answerWith(both, first.draft, 'Only lint.'), { answers: [['Use files.'], ['Only lint.']] })
})

test('a question that takes no words leaves the message where it is, and says so', () => {
  const closed = model([{ ...one, other: false }])
  assert.equal(acceptsText(closed, undefined), false)
  assert.equal(answerWith(closed, undefined, 'Use files.'), null)
  assert.equal(answerLine(closed, undefined), 'This question takes only the answers it lists.')
  const plain = { ...model([one]), structured: false }
  assert.equal(acceptsText(plain, undefined), false, 'an older question takes one of its choices only')
})

test('the line over the box follows what is picked and attached', () => {
  const open = model([one])
  const picked = { step: 0, values: [{ ...blank, selected: [0] }] }
  assert.equal(hasPicks(open, undefined), false)
  assert.equal(answerLine(open, undefined), 'Your message answers the question.')
  assert.equal(answerLine(open, picked), 'Your message is sent with what you picked.')
  assert.equal(answerLine(open, picked, { attached: true }), 'An answer can only be text.')
})
