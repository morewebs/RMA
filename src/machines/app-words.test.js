import assert from 'node:assert/strict'
import test from 'node:test'
import { appLine } from './app-words.js'

const app = (more) => ({ accounts: { supported: true }, ready: true, signedOut: false, canSignIn: false, usingApiKey: false, statusLabel: 'Installed', defaultSignin: 'Ready', ...more })
const out = app({ ready: false, signedOut: true, canSignIn: true, defaultSignin: 'Not signed in' })
const work = { id: 'work', status: 'ready' }
const client = { id: 'client', status: 'disconnected' }

test('an App with one sign-in says whether it works', () => {
  assert.deepEqual(appLine(app(), []), { text: 'Ready', signIn: false })
  assert.deepEqual(appLine(out, []), { text: '', signIn: true })
})

test('added accounts are counted with the App’s own sign-in', () => {
  assert.equal(appLine(app(), [work]).text, '2 accounts')
  assert.equal(appLine(app(), [work, client]).text, '1 of 3 signed out')
})

test('an App that is signed out itself asks for nothing while an added account works', () => {
  assert.deepEqual(appLine(out, [work]), { text: '1 account', signIn: false })
  assert.deepEqual(appLine(out, [client]), { text: 'Signed out', signIn: false })
})

test('nothing is asked before the accounts are known', () => {
  assert.deepEqual(appLine(out, null), { text: '', signIn: false })
  assert.equal(appLine(app(), null).text, 'Ready')
})

test('an App without accounts keeps its own words', () => {
  assert.deepEqual(appLine(app({ accounts: { supported: false } }), []), { text: 'Installed', signIn: false })
  assert.equal(appLine({ ...out, accounts: { supported: false } }, []).signIn, true)
})
