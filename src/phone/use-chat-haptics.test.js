import assert from 'node:assert/strict'
import test from 'node:test'
import { feltChange } from './use-chat-haptics.js'

const chat = (more) => ({ id: 'a', open: false, asks: null, failed: false, ...more })

test('a finished reply is felt once, a failed one is not', () => {
  assert.equal(feltChange(chat({ open: true }), chat()), 'success')
  assert.equal(feltChange(chat(), chat()), null)
  assert.equal(feltChange(chat({ open: true }), chat({ failed: true })), null)
})

test('each new request is felt when it comes, and not while it waits', () => {
  assert.equal(feltChange(chat({ open: true }), chat({ open: true, asks: '1' })), 'warning')
  assert.equal(feltChange(chat({ open: true, asks: '1' }), chat({ open: true, asks: '1' })), null)
  assert.equal(feltChange(chat({ open: true, asks: '1' }), chat({ open: true, asks: '2' })), 'warning')
  assert.equal(feltChange(chat({ open: true, asks: '1' }), chat({ open: true })), null)
})

test('opening a chat says nothing', () => {
  assert.equal(feltChange(null, chat({ asks: '1' })), null)
  assert.equal(feltChange(chat({ open: true }), chat({ id: 'b', asks: '1' })), null)
})
