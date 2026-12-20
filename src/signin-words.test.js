// The reading the sign-in sheet does over the harness's own words: which
// address to open, which aside belongs before it, and how to name the address
// so it fits on a line. Pinned here so the sheet never has to guess.

import assert from 'node:assert/strict'
import test from 'node:test'
import { addressLabel, addressToOpen, appDeviceCode, asideAbout, readCodexSignIn, readSignInWords } from './signin-words.js'

// The shape codex prints, shortened: a local server, an authorize address, and
// an aside for machines without a desktop.
const codex = [
  'Starting local login server on http://localhost:1455.',
  'If your browser did not open, navigate to this URL to authenticate:',
  'https://auth.openai.com/oauth/authorize?response_type=code&client_id=app_EMoam&redirect_uri=http%3A%2F%2F127.0.0.1%3A1455%2Fauth%2Fcallback&code_challenge=DRXOnVbPzBi&scope=openid',
  'On a remote or headless machine? Use `codex login --device-auth` instead.',
]

test('the address to open is the authorize one, not the local server', () => {
  assert.match(addressToOpen(codex), /^https:\/\/auth\.openai\.com\/oauth\/authorize\?/)
})

test('a full stop after an address belongs to the sentence', () => {
  const words = ['Open https://example.com/sign-in. Then finish.']
  assert.equal(addressToOpen(words), 'https://example.com/sign-in')
})

test('the aside about a headless machine is lifted verbatim', () => {
  assert.equal(
    asideAbout(codex),
    'On a remote or headless machine? Use `codex login --device-auth` instead.',
  )
  assert.equal(asideAbout(['nothing to see here']), null)
})

test('an address is named by its host, because the query is unreadable', () => {
  assert.equal(addressLabel(codex[2]), 'auth.openai.com')
  assert.equal(addressLabel('http://localhost:1455'), 'localhost:1455')
})

test('with no address there is nothing to open, and the words are kept', () => {
  const read = readSignInWords(['The harness wants a paste of its code.'])
  assert.equal(read.address, null)
  assert.equal(read.aside, null)
  assert.deepEqual(read.words, ['The harness wants a paste of its code.'])
  // Anything that is not a line of words is not a line.
  assert.deepEqual(readSignInWords([null, 3, 'ok']).words, ['ok'])
})

test('a callback or incidental help link never launches a browser while waiting for the login URL', () => {
  const initial = [
    'Starting local server at http://[::1]:1455.',
    'Troubleshooting https://example.com/docs/troubleshooting#connections',
  ]
  assert.equal(addressToOpen(initial.slice(0, 1)), null)
  assert.equal(readSignInWords(initial).autoAddress, null)
  assert.equal(readSignInWords([...initial, 'https://x.example/device']).autoAddress, 'https://x.example/device')
  assert.equal(readSignInWords(['Sign in: http://x.example/device']).autoAddress, null)
  assert.equal(readSignInWords(['Sign in: https://user@x.example/device']).address, null)
})

test('a device code needs a verification prompt unless the managed flow already validated it', () => {
  assert.equal(appDeviceCode(['Device code: GROK-1234'], false), 'GROK-1234')
  assert.equal(appDeviceCode(['Enter this one-time code:', 'ABC-1234'], false), 'ABC-1234')
  assert.equal(appDeviceCode(['https://auth.openai.com/codex/device', 'ABC-1234'], true), 'ABC-1234')
  assert.equal(appDeviceCode(['Paste the authorization code here:', 'WAITING'], false), null)
})

test('typed Codex browser handoff is manual and only accepts the provider authorize page', () => {
  const [callback, , authorize, help] = codex
  assert.deepEqual(readCodexSignIn([callback, authorize, help], 'browser_oauth'), {
    address: authorize, autoAddress: null, deviceCode: null,
  })
  for (const rejected of [
    callback, help, authorize.replace('auth.openai.com', 'auth.openai.com.example.com'),
    authorize.replace('127.0.0.1', 'example.com'), authorize + '&code=SECRET',
    authorize + '&redirect_uri=https://example.com',
  ]) {
    assert.equal(readCodexSignIn([rejected], 'browser_oauth').address, null)
  }
})

test('typed Codex device sign-in only opens the verification page and displays its code', () => {
  const address = 'https://auth.openai.com/codex/device'
  assert.deepEqual(readCodexSignIn([address, 'TEST-1234'], 'device_code'), {
    address, autoAddress: address, deviceCode: 'TEST-1234',
  })
  assert.equal(readCodexSignIn([address, 'Unexpected text'], 'device_code').deviceCode, null)
  assert.equal(readCodexSignIn([codex[2], 'TEST-1234'], 'device_code').address, null)
})

test('ChatGPT plan handoff only opens its dedicated authorize page on request', () => {
  const address = codex[2].replace('/oauth/authorize', '/api/accounts/authorize')
  assert.deepEqual(readCodexSignIn([address, 'TEST-1234'], 'chatgpt_plan'), {
    address, autoAddress: null, deviceCode: null,
  })
  assert.equal(readCodexSignIn([address], 'browser_oauth').address, null)
  for (const rejected of [
    codex[2], address.replace('127.0.0.1', 'localhost'), address.replace('127.0.0.1', '127.0.0.2'),
    address.replace('https://', 'http://'), address.replace('auth.openai.com', 'auth.openai.com.example.com'),
    address + '&id_token_hint=SECRET', address + '&REFRESH_TOKEN=SECRET', address + '#code=SECRET',
    address + '&redirect_uri=https://example.com',
  ]) {
    assert.equal(readCodexSignIn([rejected], 'chatgpt_plan').address, null)
  }
})
