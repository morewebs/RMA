import assert from 'node:assert/strict'
import test from 'node:test'
import { appFor, continueShared } from './continue-shared.js'

const newChats = { start: { mode: 'last' }, setups: [], permissions: 'default' }
const apps = [{ id: 'codex', available: true }, { id: 'claude', available: true }, { id: 'pi', available: false }]
const said = (seq, role, text) => ({ type: 'message.added', seq, message: { id: 'm' + seq, role, turn: 0, text } })
const row = { id: 's', app: 'claude', title: 'Listed', email: 'a@x.dev', mine: false }

test('the copy runs the same App when this computer has it, else one that is ready', () => {
  assert.equal(appFor('claude', apps, newChats).id, 'claude')
  assert.ok(['codex', 'claude'].includes(appFor('pi', apps, newChats).id))
  assert.equal(appFor('claude', [], newChats), null)
})

test('the copy carries the whole conversation, whose it was, and none of the steps', async () => {
  const sent = []
  const api = { call: async (...call) => { sent.push(call); return { id: 'new' } } }
  const ask = async ({ before }) => {
    assert.equal(before, 3)
    return { part: 'p', next: 4, events: [said(1, 'user', 'first'), { type: 'tool.started', seq: 2, name: 'Read', call_id: 's2' }], before: null }
  }
  const live = { app: 'claude', title: 'Now', part: 'p', events: [said(3, 'assistant', 'second')], before: 3 }
  assert.deepEqual(await continueShared({ ask, row, live, api, apps, synced: true, newChats }), { session: { id: 'new' } })
  const [method, path, body] = sent[0]
  assert.deepEqual([method, path], ['POST', '/sessions/from-shared'])
  assert.deepEqual([body.harness, body.title, body.from, body.synced], ['claude', 'Now', 'a@x.dev', true])
  assert.deepEqual(body.messages, [{ role: 'user', text: 'first' }, { role: 'assistant', text: 'second' }])
})

test('it says so when there is no App, or nothing was said yet', async () => {
  const api = { call: () => assert.fail('nothing is made') }
  const live = { app: 'claude', title: 'Now', events: [], before: null }
  assert.match((await continueShared({ ask: null, row, live, api, apps: [], newChats })).refused, /No App is set up/)
  assert.match((await continueShared({ ask: null, row, live, api, apps, newChats })).refused, /nothing in this chat to continue/)
})
