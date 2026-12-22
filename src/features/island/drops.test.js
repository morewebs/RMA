import assert from 'node:assert/strict'
import { test } from 'node:test'
import { acceptDrops, refuseDrops } from './drops.js'

const drag = (target, type) => {
  const event = new Event(type, { cancelable: true })
  event.dataTransfer = { dropEffect: 'copy' }
  target.dispatchEvent(event)
  return event
}

test('the island accepts no drop, so the webview never opens a dragged file or link', () => {
  const target = new EventTarget()
  const stop = refuseDrops(target)
  for (const type of ['dragenter', 'dragover', 'drop']) {
    const event = drag(target, type)
    assert.deepEqual([event.defaultPrevented, event.dataTransfer.dropEffect], [true, 'none'], type)
  }
  stop()
  assert.equal(drag(target, 'drop').defaultPrevented, false)
})

const fileDrag = (target, type, files = []) => {
  const event = new Event(type, { cancelable: true })
  event.dataTransfer = { dropEffect: 'none', types: ['Files'], files }
  target.dispatchEvent(event)
  return event
}

test('dragged files are accepted, and only the outermost enter and leave are told', () => {
  const target = new EventTarget()
  const told = []
  const stop = acceptDrops(target, {
    enter: () => told.push('enter'),
    leave: () => told.push('leave'),
    drop: (event) => told.push(`drop ${event.dataTransfer.files.length}`),
  })
  fileDrag(target, 'dragenter')
  fileDrag(target, 'dragenter')
  assert.equal(fileDrag(target, 'dragover').dataTransfer.dropEffect, 'copy')
  fileDrag(target, 'dragleave')
  fileDrag(target, 'dragleave')
  fileDrag(target, 'dragenter')
  assert.equal(fileDrag(target, 'drop', ['a']).defaultPrevented, true)
  assert.deepEqual(told, ['enter', 'leave', 'enter', 'drop 1'])
  // A dragged link is still refused.
  assert.equal(drag(target, 'drop').dataTransfer.dropEffect, 'none')
  stop()
  assert.equal(fileDrag(target, 'drop').defaultPrevented, false)
})

// Chromium sends no dragleave to a node that was taken out of the page, and the
// island redraws itself under the first dragenter.
test('a drag that leaves is heard even when a node it entered has been replaced', () => {
  const handlers = {}
  const target = { addEventListener: (type, fn) => { handlers[type] = fn }, removeEventListener: () => {} }
  const told = []
  acceptDrops(target, { enter: () => told.push('enter'), leave: () => told.push('leave') })
  const at = (type, node) => handlers[type]({
    type, target: node, preventDefault: () => {}, dataTransfer: { types: ['Files'] },
  })
  const old = { isConnected: true }
  const tabs = { isConnected: true }
  const zone = { isConnected: true }
  at('dragenter', old)
  old.isConnected = false
  at('dragenter', tabs)
  at('dragenter', zone)
  at('dragleave', tabs)
  assert.deepEqual(told, ['enter'], 'still over the island')
  at('dragleave', zone)
  assert.deepEqual(told, ['enter', 'leave'])
  at('dragenter', zone)
  assert.deepEqual(told, ['enter', 'leave', 'enter'])
})
