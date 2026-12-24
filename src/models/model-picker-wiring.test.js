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

test('folding is eased by the shared fold, and the question covers rows instead of moving them', () => {
  assert.match(picker, /<MotionFold open=\{section\.open\}>/)
  const css = read('./model-picker.css')
  assert.match(css, /\.mp-ask \{[^}]*position: absolute/)
  assert.match(css, /@media \(prefers-reduced-motion: no-preference\) \{\s*html:not\(\[data-reduce-motion\]\) \.mp-ask/)
})

test('a move to another source in a chat is asked about, and a working App is not cut off', () => {
  assert.match(menu, /Restarts \$\{appName\} and keeps the conversation/)
  assert.match(menu, /if \(chat && groups && !sameSource\(pick\.source, selected\.source\)\) setAsking\(id\)/)
  assert.match(menu, /is still working\. Wait for it to finish, or stop it first\./)
})

test('both composers use the one model menu and add models over the chat', () => {
  for (const file of ['../NewChat.jsx', '../ChatView.jsx']) {
    const view = read(file)
    assert.match(view, /<ModelPicker/, file)
    assert.match(view, /<AddModels web=\{web\} onAdded=/, file)
    assert.doesNotMatch(view, /initialConnect/, file)
    assert.doesNotMatch(view, /EndpointManager|Model provider|endpointModelsFor/, file)
    // A paired phone never asks a machine for its connections.
    assert.match(view, /const machineModels = paired/, file)
  }
})

test('what was added is picked in a new chat, and asked about in one that runs', () => {
  assert.match(read('../NewChat.jsx'), /if \(works\.includes\(currentHarness\.id\)\) pickModel\(pick\)/)
  assert.match(read('../ChatView.jsx'), /openModelPicker\(\{ reveal: true, pending: model && !problem \? connectionRowId/)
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
