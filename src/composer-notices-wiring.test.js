import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

const read = (name) => readFileSync(new URL(name, import.meta.url), 'utf8').replace(/\r\n/g, '\n')
const chat = read('ChatView.jsx')
const box = chat.slice(chat.indexOf('<div className="cv-box"'), chat.indexOf('className={`cv-foot'))

test('Enter answers an open question, and only its own button dismisses it', () => {
  const send = chat.slice(chat.indexOf('dispatch.current = async'), chat.indexOf('const goOut'))
  assert.match(send, /chosen === 'dismiss' && pendingQuestion \? 'dismiss' : followUpDelivery\(delivery, chosen, behind\)/)
  assert.match(send, /if \(way === 'answer'\) return answerQuestion\(message\.message\)/)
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

test('an archived chat says so in its box, with the way back', () => {
  assert.match(box, /<BoxNotice open=\{Boolean\(archived\?\.has\(chat\.id\)\)\} kind="note"/)
  assert.match(box, /onClick=\{\(\) => setChatArchived\(chat\.id, false\)\}>Unarchive</)
})

test('what people write is laid out by its own direction', () => {
  for (const file of ['ChatView.jsx', 'NewChat.jsx', 'BotStart.jsx']) {
    for (const [field] of read(file).matchAll(/<textarea[\s\S]*?rows=\{1\}/g)) assert.match(field, /dir="auto"/, file)
  }
  assert.equal(chat.match(/<div className="pv" dir="auto">\{item\.text\}<\/div>/g).length, 2, 'with pictures and without')
  assert.match(read('chatview.css'), /\.cv-user > \.pv,[\s\S]{0,120}unicode-bidi: plaintext/)
})
