import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

const read = (name) => readFileSync(new URL(name, import.meta.url), 'utf8')

test('both desktop panes and signed-in web shell rename their own chat', () => {
  const app = read('./App.jsx')
  assert.match(app, /<ChatView key=\{chat\.id\}[^\n]*\n\s*onRename=\{\(\) => openRename\(chat\.id\)\}/)
  assert.match(app, /<ChatView key=\{paneChat\.id\}[^\n]*\n\s*onRename=\{\(\) => openRename\(paneChat\.id\)\}/)
  assert.match(read('./web/WebShell.jsx'), /onRename=\{paired \? null : \(\) => openRename\(paneChat\.id\)\}/)
  assert.match(read('./ChatView.jsx'), /<ChatHeader[\s\S]*onRename=\{onRename\}/)
  // The name in the header is edited in place, through the same save.
  assert.match(app, /onRetitle=\{\(next\) => renameTo\(chat\.id, next\)\}/)
  assert.match(app, /onRetitle=\{\(next\) => renameTo\(paneChat\.id, next\)\}/)
  assert.match(app, /<SplitArea[\s\S]*onRetitle=\{renameTo\}/)
  assert.match(read('./web/WebShell.jsx'), /onRetitle=\{paired \? null : renameTo\}/)
})

test('composer actions are icon-only, stop interrupts cleanly, and sending auto-resumes stopped chats', () => {
  const view = read('./ChatView.jsx')
  assert.match(view, /const runControl = \(action\) => control\(action, \{ report: setRunError, lockComposer: false \}\)/)
  assert.match(view, /const interruptReply = \(\) => runControl\(\(\) => interruptChat\(chat\.id\)\)/)
  assert.match(view, /const endRun = \(\) => runControl\(\(\) => stopChat\(chat\.id\)\)/)
  assert.match(view, /const canCompose = !leaves && \(alive \|\| Boolean\(chat\.resumable\)\)/)
  assert.match(view, /if \(!alive && chat\.resumable\)[\s\S]*await resumeChat\(chat\.id\)/)
  assert.doesNotMatch(view, /Resume this chat to continue/)
  const actions = read('./ChatSendActions.jsx')
  assert.match(actions, /className=\{`nc-send cv-stop-button\$\{showSend \? ' is-secondary' : ''\}`\}/)
  assert.match(actions, /onClick=\{onInterrupt\}/)
  assert.match(actions, /aria-label="Stop reply"/)
  assert.match(actions, /onClick=\{onSend\}[\s\S]*disabled=\{!canSend\}/)
  assert.doesNotMatch(actions, /ContextMenu|End run|Resume|<span>Stop<\/span>/)
  assert.doesNotMatch(read('./ChatHeader.jsx'), /onInterrupt|onResume|End run/)
})

test('question options stay neutral and are actionable only while pending and reachable', () => {
  const card = read('./QuestionCard.jsx')
  assert.match(card, /item\.pending\s*\? <QuestionForm/)
  assert.match(card, /const disabled = busy \|\| sending \|\| !reachable/)
  assert.match(card, /<fieldset key=\{step\} disabled=\{disabled\}>\s*<legend/)
  assert.match(card, /const type = field\.multiple \? 'checkbox' : 'radio'/)
  assert.match(card, /type="submit"[^\n]*\n\s*disabled=\{disabled \|\| !ready\}/)
})

test('header actions reuse the existing menu, copy and details flows', () => {
  const view = read('./ChatView.jsx')
  assert.match(read('./ChatHeader.jsx'), /<ContextMenu x=\{menuAt\.x\} y=\{menuAt\.y\} anchor=\{menuAt\.anchor\}/)
  assert.match(view, /onCopy=\{\(\) => headerControl\(copyConversation\)\}/)
  assert.match(view, /if \(name === 'export'\) return copyConversation\(\)/)
  assert.match(view, /onDetails=\{\(\) => setSlashDialog\('status'\)\}/)
  assert.match(view, /<StatusModal chat=\{chat\} app=\{harnessText\}\s+device=\{where\} modelLabel=/)
  const statusModal = read('./SlashDialogs.jsx').split('export function StatusModal')[1]
  assert.match(statusModal, /useEscLayer\(true, onClose\)/)
  assert.match(statusModal, /return createPortal\([\s\S]*document\.body,/)
})

test('the send control transition respects both reduced-motion settings', () => {
  const css = read('./chatview.css')
  assert.match(css, /animation: cv-send-appear/)
  assert.match(css, /@media \(prefers-reduced-motion: reduce\) \{\s*\.cv-send-actions > \.nc-send \{\s*animation: none/)
  assert.match(css, /html\[data-reduce-motion\] \.cv-send-actions > \.nc-send \{\s*animation: none/)
})
