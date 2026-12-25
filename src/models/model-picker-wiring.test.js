// How the two-section model menu is attached to both composers. Source text,
// because the console suite has no renderer; model-sections.test.js holds what
// the sections list.

import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

const read = (file) => readFileSync(new URL(file, import.meta.url), 'utf8')
const picker = read('../PickerMenu.jsx')
const menu = read('./ModelPicker.jsx')

test('a section header is a button that says whether it is open', () => {
  const header = picker.slice(picker.indexOf('data-section={section.id}') - 200, picker.indexOf('{section.label}</span>'))
  assert.match(header, /<button\s+type="button"/)
  assert.match(header, /aria-expanded=\{section\.open\}/)
  assert.match(header, /onClick=\{\(\) => toggleSection\(section\)\}/)
})

test('Left folds, Right unfolds, and neither takes the caret keys of a search', () => {
  assert.match(picker, /if \(sections && !searching && \(e\.key === 'ArrowLeft' \|\| e\.key === 'ArrowRight'\)\)/)
  assert.match(picker, /if \(section\.open === \(e\.key === 'ArrowLeft'\)\) toggleSection\(section\)/)
  // Enter on a header folds it; on a row it picks.
  assert.match(picker, /if \(item\?\.section\) toggleSection/)
})

test('folding is eased by the shared fold', () => {
  assert.match(picker, /<MotionFold open=\{section\.open\}>/)
})

test('a pick applies without a question, and never stops a reply', () => {
  const view = read('../ChatView.jsx')
  assert.doesNotMatch(menu, /alertdialog|Restart|Stop and/)
  const picks = view.slice(view.indexOf('const waitsForReply ='), view.indexOf('// What puts a failing source right'))
  assert.match(picks, /setNextApp\(chat\.id, \{\s*harness: runApp, endpointId: connectionOf\(source\), model, appAccountId: connectionOf\(source\) \? null : nextApp\?\.appAccountId \?\? null,\s*\}\)/)
  const apps = view.slice(view.indexOf('const switchApp ='), view.indexOf('const chooseOwnModel ='))
  assert.match(apps, /if \(id === chat\.harness\) return setNextApp\(chat\.id, null\)/, 'picking the replying App takes the pick back')
  assert.match(apps, /if \(replying \|\| nextApp\) return setNextApp\(chat\.id, \{ harness: id, appAccountId \}\)/)
  assert.doesNotMatch(picks + apps, /stopChat|interruptChat/)
})

test('both composers use the one model menu and add models over the chat', () => {
  for (const file of ['../NewChat.jsx', '../ChatView.jsx']) {
    const view = read(file)
    assert.match(view, /<ModelPicker/, file)
    assert.match(view, /<AddModels web=\{web\} onAdded=/, file)
    assert.doesNotMatch(view, /initialConnect\b/, file)
    assert.doesNotMatch(view, /EndpointManager|Model provider|endpointModelsFor/, file)
    // A paired phone never asks a machine for its connections.
    assert.match(view, /const machineModels = paired/, file)
  }
})

test('what was added is picked, in a new chat and in one that runs', () => {
  assert.match(read('../NewChat.jsx'), /if \(works\.includes\(currentHarness\.id\)\) pickModel\(pick\)/)
  assert.match(read('../ChatView.jsx'), /if \(problem\) setError\([^\n]*\n\s*else if \(model\) void pickModel\(\{ model, source: added\.id \}\)/)
})

test('a menu takes the focus once, so a chat that is replying cannot pull it off a row', () => {
  assert.match(picker, /closeRef\.current\(\)/)
  assert.match(picker, /returnTo\.focus\?\.\(\{ preventScroll: true \}\)\s+\}\s+\/\/[^\n]*\s+\}, \[\]\)/)
})

test('a refused move never stops the chat', () => {
  const view = read('../ChatView.jsx')
  const move = view.slice(view.indexOf('async function moveToSource'), view.indexOf('const pickModel = async'))
  assert.match(move, /setChatEndpoint/)
  assert.doesNotMatch(move, /stopChat/)
})

test('a chat moves source and model in one request', () => {
  const view = read('../ChatView.jsx')
  assert.match(view, /setChatEndpoint\(chat\.id, connectionOf\(source\) \?\? APP_SOURCE, chatExecutor, model \|\| null\)/)
})
