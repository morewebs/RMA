import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

const read = (name) => readFileSync(new URL(name, import.meta.url), 'utf8').replace(/\r\n/g, '\n')
const chat = read('ChatView.jsx')
const box = chat.slice(chat.indexOf('<div className="cv-box"'), chat.indexOf('className={`cv-foot'))

test('Enter answers an open question, and only its own button dismisses it', () => {
  const send = chat.slice(chat.indexOf('const send = async'), chat.indexOf('const canSummarize'))
  assert.match(send, /const way = chosen === 'dismiss' && pendingQuestion \? 'dismiss' : delivery\.send/)
  assert.match(send, /if \(way === 'answer'\) await answerQuestion\(message\)/)
  assert.equal(chat.match(/send\('dismiss'\)/g).length, 1, 'one control asks for it')
  assert.match(box, /<QuestionNotice[\s\S]*?onDismiss=\{\(\) => send\('dismiss'\)\}/)
  assert.match(read('ComposerNotices.jsx'), /Dismiss and send/)
})

test('what went wrong is said in the box, above the field, and nothing under the box pushes it', () => {
  assert.match(box, /<ProblemNotice text=\{problem\}/)
  const under = chat.slice(chat.indexOf('<div className="cv-under">'))
  assert.doesNotMatch(under, /cv-error-line|nc-bound/)
  assert.match(read('chatview.css'), /\.cv-under \{[^}]*height: 20px/)
  assert.match(read('ComposerNotices.jsx'), /<MotionFold open=\{open\}>/)
})
