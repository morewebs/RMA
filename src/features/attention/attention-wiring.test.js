import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'

const read = (path) => readFileSync(new URL(`../../${path}`, import.meta.url), 'utf8')

test('a chat row draws its live line inside the titles, veiled in privacy mode', () => {
  const sidebar = read('Sidebar.jsx')
  const titles = sidebar.slice(sidebar.indexOf('<div className="chat-titles">'))
  assert.match(titles.slice(0, titles.indexOf('</div>\n          {!phone')), /<RowLive record=\{row\.record\}/)
  assert.match(sidebar, /record: recordIsCurrent\(session, live\) \? live : null/)
  assert.match(read('features/attention/RowLive.jsx'), /at-live-words pv/)
})

test('the feature moves only when motion is welcome, in tokens', () => {
  const css = read('features/attention/attention.css')
  const calm = css.indexOf('@media (prefers-reduced-motion: no-preference)')
  assert.ok(calm > 0)
  assert.doesNotMatch(css.slice(0, calm), /animation|transition/)
  for (const rule of css.slice(calm).matchAll(/^\s*([^\n{@]*)\{[^}]*(?:animation|transition):/gm)) {
    assert.match(rule[1], /html:not\(\[data-reduce-motion\]\)/)
  }
  assert.doesNotMatch(css, /box-shadow|#[0-9a-f]{3}|\u2014/i)
})

test('both request cards take keys only from inside, after the click guard', () => {
  const chat = read('ChatView.jsx')
  assert.match(chat, /<div className="cv-decision" data-decision=\{item\.id\} onKeyDown=\{onKeyDown\}>/)
  assert.match(chat, /armed: guard\.ready\(\)/)
  assert.match(chat, /aria-keyshortcuts=\{hint\}/)
  assert.match(read('QuestionCard.jsx'), /cardKey\(event, numbered, \{ typing: takesText\(event\.target\), armed: guard\.ready\(\) \}\)/)
})

test('a second request arriving never moves the buttons of the one on screen', () => {
  const chat = read('ChatView.jsx')
  const actions = chat.indexOf('aria-label="Approval options"')
  assert.ok(chat.indexOf("t('Request {position} of {total}', place)") > actions, 'the counter sits after the buttons')
})

test('the web console sounds the answer just given, as the desktop one does', () => {
  for (const file of ['state/console.jsx', 'web/console.jsx']) {
    assert.match(read(file), /playCue\(answerCue\(choice, asked\?\.request\)\)/, file)
  }
})

test('both shells tell the list which composer a dropped file belongs to', () => {
  for (const file of ['App.jsx', 'web/WebShell.jsx']) assert.match(read(file), /composerKeyFor=\{composerKeyFor\}/, file)
  assert.match(read('Sidebar.jsx'), /key: composerKeyFor\?\.\(row\.id\)/)
})
