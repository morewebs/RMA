// The web console's pending sign-in storage. The browser is the device, so
// this is the only place a PKCE verifier and state can wait for the gateway's
// return. Two sign-ins must not overwrite each other: a second tab or a
// double click used to leave the first callback with somebody else's state.

import assert from 'node:assert/strict'
import test from 'node:test'

const store = new Map()
globalThis.localStorage = {
  getItem: (key) => (store.has(key) ? store.get(key) : null),
  setItem: (key, value) => store.set(key, String(value)),
  removeItem: (key) => store.delete(key),
}

const tab = new Map()
globalThis.sessionStorage = {
  getItem: (key) => tab.get(key) ?? null,
  setItem: (key, value) => tab.set(key, String(value)),
  removeItem: (key) => tab.delete(key),
}

const { clearPending, clearTokens, leaveForSignOut, loadPending, loadTokens, markSignInSeen, onSignedOut, savePending, saveTokens, signInSeen } = await import('./session.js')

const pending = (state, verifier = `v-${state}`) => ({
  state,
  verifier,
  redirect: 'https://rma.moreweb.space/app/',
  api: 'https://api.moreweb.space/v1/openremote',
  issuer: 'https://auth.moreweb.space/v1/auth',
})

test('two sign-ins keep their own state and verifier', () => {
  store.clear()
  assert.equal(savePending(pending('a')), true)
  assert.equal(savePending(pending('b')), true)
  assert.equal(loadPending('a').verifier, 'v-a')
  assert.equal(loadPending('b').verifier, 'v-b')
})

test('clearing one sign-in leaves the other for its own callback', () => {
  store.clear()
  savePending(pending('a'))
  savePending(pending('b'))
  clearPending('a')
  assert.equal(loadPending('a'), null)
  assert.equal(loadPending('b').verifier, 'v-b')
  clearPending('b')
  assert.equal(loadPending('b'), null)
})

test('a pending written by the old single-slot build still finishes', () => {
  store.clear()
  store.set('openremote-web-signin', JSON.stringify(pending('legacy')))
  assert.equal(loadPending('legacy').verifier, 'v-legacy')
})

test('a sign-in that can no longer be in flight is not returned', () => {
  store.clear()
  store.set(
    'openremote-web-signin',
    JSON.stringify({ stale: { ...pending('stale'), savedAt: Date.now() - 60 * 60_000 } }),
  )
  assert.equal(loadPending('stale'), null)
})

test('storage that refuses the write says so instead of pretending', () => {
  store.clear()
  const setItem = globalThis.localStorage.setItem
  globalThis.localStorage.setItem = () => {
    throw new Error('denied')
  }
  assert.equal(savePending(pending('a')), false)
  globalThis.localStorage.setItem = setItem
})

// A second copy of the module is the same page after a reload.
const reload = (name) => import(`./session.js?${name}`)

test('a tab goes straight to the account page once, and waits after a sign-in ended', async () => {
  tab.clear()
  assert.equal(signInSeen(), false)
  assert.equal(markSignInSeen(), true)
  assert.equal(signInSeen(), true)
  assert.equal((await reload('arrived')).signInSeen(), true)
  tab.clear()
  clearTokens()
  assert.equal((await reload('signed-out')).signInSeen(), true, 'a sign-in that ended waits for a click')
})

test('leaving to sign out on moreweb drops the sign-in, and coming back goes straight on', () => {
  saveTokens({ access: 'a', refresh: 'r', expiresAt: 0 })
  markSignInSeen()
  leaveForSignOut()
  assert.equal(loadTokens(), null)
  assert.equal(signInSeen(), false)
})

test('a page hears that its sign-in ended, until it stops listening', () => {
  let heard = 0
  const stop = onSignedOut(() => { heard += 1 })
  clearTokens()
  assert.equal(heard, 1)
  stop()
  clearTokens()
  assert.equal(heard, 1)
})

test('a browser that will not keep the mark is never sent on by itself', async () => {
  tab.clear()
  const setItem = globalThis.sessionStorage.setItem
  globalThis.sessionStorage.setItem = () => { throw new Error('denied') }
  try {
    const page = await reload('denied')
    assert.equal(page.signInSeen(), false)
    page.clearTokens()
    assert.equal(page.signInSeen(), true, 'it still waits for a click')
    assert.equal(page.markSignInSeen(), false, 'and the page can tell that a reload would forget')
  } finally { globalThis.sessionStorage.setItem = setItem }
})
