import assert from 'node:assert/strict'
import { test } from 'node:test'
import { refuseDrops } from './drops.js'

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
