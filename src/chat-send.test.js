import assert from 'node:assert/strict'
import test from 'node:test'
import { chatSendActions, composerDelivery, followUpDelivery } from './chat-send.js'

test('Enter steers and the queue shortcut waits, even before the status catches up', () => {
  for (const status of ['working', 'running', 'waiting', 'idle']) {
    const delivery = composerDelivery(status)
    const behind = status === 'idle'
    assert.equal(followUpDelivery(delivery, null, behind), 'steer')
    assert.equal(followUpDelivery(delivery, 'queue', behind), 'queue')
  }
  for (const chosen of [null, 'queue']) {
    assert.equal(followUpDelivery(composerDelivery('idle'), chosen, false), 'prompt')
    assert.equal(followUpDelivery(composerDelivery('running', { takesText: true }), chosen, true), 'answer')
    assert.equal(followUpDelivery(composerDelivery('running', { blocking: true }), chosen, true), null)
  }
})

test('the send spot stops a live reply but makes room for a draft', () => {
  for (const status of ['starting', 'running', 'working', 'waiting']) {
    const chat = { status }
    assert.deepEqual(chatSendActions(chat, { reachable: true }), { runAction: 'interrupt', showSend: false })
    assert.deepEqual(chatSendActions(chat, { reachable: true, hasDraft: true }), { runAction: 'interrupt', showSend: true })
  }
})

test('stopped and failed chats keep Send instead of a separate Resume button', () => {
  for (const status of ['stopped', 'failed']) {
    assert.deepEqual(chatSendActions({ status, resumable: true }, { reachable: true, hasDraft: true }),
      { runAction: null, showSend: true })
    assert.deepEqual(chatSendActions({ status, resumable: true }, { reachable: true }),
      { runAction: null, showSend: true })
    assert.deepEqual(chatSendActions({ status }, { reachable: true }), { runAction: null, showSend: true })
  }
  for (const status of ['idle', 'running', 'stopped']) {
    assert.deepEqual(chatSendActions({ status, resumable: true }, { reachable: false, hasDraft: true }),
      { runAction: null, showSend: true })
  }
  assert.deepEqual(chatSendActions({ status: 'idle' }, { reachable: true }), { runAction: null, showSend: true })
})
