// The web sign-in surface's callback, wired: the page that comes back from
// the gateway reads and clears only the state it was given, and the sign-in
// button cannot start a second sign-in over the first. Source text, like the
// repo's other wiring checks.

import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

const view = () => readFileSync(new URL('./SignInSurface.jsx', import.meta.url), 'utf8')

test('a callback reads and clears only the state it came back with', () => {
  const source = view()
  assert.match(source, /const pending = loadPending\(state\)/)
  assert.match(source, /clearPending\(state\)/)
  assert.doesNotMatch(source, /const pending = loadPending\(\)/)
})

test('the sign-in button cannot start two sign-ins', () => {
  const source = view()
  assert.match(source, /if \(busy.current\) return/)
  assert.match(source, /disabled=\{starting\}/)
  assert.match(source, /const saved = savePending\(/)
  assert.match(source, /if \(!saved\)/)
})

test('sign-in goes straight to the workspace without a machine or a second set of tabs', () => {
  const source = view()
  const paired = readFileSync(new URL('./PairedEntry.jsx', import.meta.url), 'utf8')
  assert.doesNotMatch(source, /web-signin-sidebar/)
  assert.doesNotMatch(paired, /web-signin-sidebar/)
  assert.doesNotMatch(source, /web-signin-topbar|listMachines|requestedMachine/)
  assert.match(source, /onReady\(gateway, next\)/)
})

test('arriving signed out goes straight to the account page, once, and only on rma.sh', () => {
  const source = view()
  assert.match(source, /!embeddedAccount && redirect === APP_REDIRECT && !signInSeen\(\)/)
  assert.match(source, /const kept = markSignInSeen\(\)\s+if \(direct && kept\) \{ void signIn\(\); return \}\s+setDirect\(false\)/)
  // Back from the account page restores the button, not a stuck message.
  const restore = source.match(/const restore = \(event\) => \{([\s\S]*?)\n\s*window\.addEventListener/)?.[1] ?? ''
  assert.match(restore, /event\.persisted/)
  assert.match(restore, /setDirect\(false\)/)
})
