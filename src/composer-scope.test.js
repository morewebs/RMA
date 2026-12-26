import assert from 'node:assert/strict'
import test from 'node:test'
import { chatMade, forgetShares, sharedWith } from './browser-share.js'
import { composerChatId, scopedComposerKey } from './composer-scope.js'

test('split New chat drafts and their browser shares have separate identities', () => {
  const first = scopedComposerKey('new', 'left'), second = scopedComposerKey('new', 'right')
  assert.notEqual(first, second)
  assert.equal(composerChatId(first), 'new')
  forgetShares()
  const told = []
  sharedWith(first, id => told.push(id))
  chatMade('chat-right', id => told.push(id), second)
  assert.deepEqual(told, [])
  chatMade('chat-left', id => told.push(id), first)
  assert.deepEqual(told, ['chat-left'])
  sharedWith(scopedComposerKey('chat-left', 'left'), id => told.push(id))
  assert.deepEqual(told, ['chat-left', 'chat-left'])
})
