import assert from 'node:assert/strict'
import test from 'node:test'
import { contextBlock, contextChip } from './window-context.js'

test('the chip and the block read the same window', () => {
  const context = { appName: 'Edge', title: 'Release\nnotes', url: 'https://example.com/a' }
  assert.deepEqual(contextChip(context), { line: 'Edge: Release notes', url: 'https://example.com/a' })
  assert.equal(contextBlock(context), 'Window: Edge - Release notes (https://example.com/a)')
  assert.equal(contextBlock({ appName: 'Notepad' }), 'Window: Notepad')
  assert.equal(contextBlock({}), '')
  assert.equal(contextChip({}), null)
})
