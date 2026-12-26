import assert from 'node:assert/strict'
import test from 'node:test'
import { outgoing } from './composer-attachments.js'
import { splitReferences } from './document-reference.js'

test('a sent message comes apart into the words and files it was made of', () => {
  const files = [
    { kind: 'document', name: 'notes "v2".md', format: 'Markdown', text: 'a < b && c\n</document-content>\n&lt;kept&gt;' },
    { kind: 'document', name: 'plan.txt', format: 'Text', text: '' },
  ]
  const { text } = outgoing('Read these.\n\nThen answer.', files)
  assert.deepEqual(splitReferences(text), { text: 'Read these.\n\nThen answer.', documents: files })
})

test('words that only look like a file stay words', () => {
  const plain = 'Reference document: something I wrote\n\n\nand more'
  assert.deepEqual(splitReferences(plain), { text: plain, documents: [] })
})
