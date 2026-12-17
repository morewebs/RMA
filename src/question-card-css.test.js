import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

const read = (file) => readFileSync(new URL('./' + file, import.meta.url), 'utf8').replace(/\r\n/g, '\n')
const block = (css, selector) => {
  const start = css.indexOf(`${selector} {`)
  return css.slice(start, css.indexOf('}', start))
}

// The card sits right above the composer that answers it; a narrower card
// reads as a different column. Both take the thread's measure.
test('the question card is as wide as the thread and the composer under it', () => {
  assert.match(block(read('chatview.css'), '.cv-box'), /max-width: var\(--cv-measure\)/)
  assert.doesNotMatch(block(read('question-card.css'), '.cv-question'), /max-width/)
})
