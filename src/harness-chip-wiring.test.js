// Selection opens the App picker; management remains an explicit footer
// action. Selecting another App changes the existing chat's binding.
//
// Source text, like the repo's other wiring checks: this is the half a pure
// test cannot see, and a call site that loses its import is still valid text.

import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

const read = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')

test('App selection opens a working picker and management is an explicit action', () => {
  const view = read('ChatView.jsx')
  assert.match(view, /onClick=\{togglePicker\('harness'\)\}/)
  assert.match(view, /aria-expanded=\{picker\?\.kind === 'harness'\}/)
  assert.match(view, /kind === 'harness' && <PickerMenu label="App"/)
  assert.match(view, /switchChatApp\(chat\.id, chat\.harness, id, appAccountId\)/)
  assert.doesNotMatch(view, /onChooseApp/)
  // It opens on the App picked in the composer, not on the first one.
  assert.match(view, /setManagingHarnesses\(runApp \?\? true\)[^\n]*>Manage apps…<\/button>/)
  const fresh = read('NewChat.jsx')
  assert.match(fresh, /setManagingHarnesses\(currentHarness\?\.id \?\? true\)/)
  assert.match(fresh, /leaveHarness\('manage'\)\}>Manage apps…<\/button>/)
  assert.match(view, /\{managingHarnesses && !paired && createPortal\(/)
  assert.match(view, /<HarnessManagerModal/)
})

test('the App, the model and the permission are one press away in every composer, folded or not', () => {
  for (const file of ['ChatView.jsx', 'NewChat.jsx']) {
    const source = read(file)
    for (const start of ['<button', '<ModelButton']) {
      assert.doesNotMatch(source, new RegExp(`compact(Controls)? && ${start}`), `${file} keeps every control when folded`)
    }
    for (const control of ['data-picker="harness"', '<ModelButton', 'data-picker="permission"']) assert.ok(source.includes(control), `${file}: ${control}`)
    assert.doesNotMatch(source, /ComposerOptions|Chat options/, `${file} has no second menu for what did not fit`)
  }
})

// The wiring checks read source text, and source text does not care whether a
// name is bound. This one did not: the chip's title called `harnessName` while
// the view imported only `harnessLabel`, so the suite stayed green and the app
// threw `ReferenceError: harnessName is not defined` the moment a chat with a
// harness rendered. Every harness-names helper a view calls has to be imported
// by that view.
test('a view imports every harness-names helper it calls', () => {
  const view = read('ChatView.jsx')
  const imported = view.match(/import \{([^}]*)\} from '\.\/harness-names\.js'/)
  assert.ok(imported, 'ChatView.jsx imports from harness-names.js')
  const bound = imported[1].split(',').map((name) => name.trim())
  for (const helper of ['harnessLabel', 'harnessName']) {
    const called = new RegExp(`\\b${helper}\\s*\\(`).test(view)
    if (called) {
      assert.ok(
        bound.includes(helper),
        `ChatView.jsx calls ${helper}() but does not import it - that is a ReferenceError at render time`,
      )
    }
  }
})

test('App switching uses a different route from ordinary chat settings', () => {
  const http = readFileSync(
    new URL('../daemon/crates/openremote-daemon/src/http.rs', import.meta.url),
    'utf8',
  )
  const body = http.match(/struct SettingsBody \{[\s\S]*?\n\}/)
  assert.ok(body, 'the settings body is declared')
  assert.doesNotMatch(body[0], /harness/)
  assert.match(body[0], /request_id: String/)
  assert.match(body[0], /permission_mode: Option<String>/)
  assert.match(http, /route\("\/sessions\/\{id\}\/app", post\(post_session_app\)\)/)
  for (const file of ['App.jsx', 'web/WebShell.jsx', 'ChatWindowShell.jsx']) {
    assert.doesNotMatch(read(file), /onChooseApp|choosePaneApp/)
  }
})
