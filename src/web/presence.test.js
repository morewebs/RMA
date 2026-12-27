import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { createPresence, outdates } from './presence.js'

const read = (file) => readFileSync(new URL(file, import.meta.url), 'utf8')
const devices = [{ id: 'm1', online: false }, { id: 'm2', online: true }]

test('a computer that comes back or leaves makes the list out of date', () => {
  assert.equal(outdates(devices, { type: 'presence', id: 'm1', online: true }), true)
  assert.equal(outdates(devices, { type: 'presence', id: 'm2', online: false }), true)
  assert.equal(outdates(devices, { type: 'devices_changed' }), true)
})

test('hearing what the list already says asks for nothing', () => {
  assert.equal(outdates(devices, { type: 'presence', id: 'm2', online: true }), false)
  assert.equal(outdates(devices, { type: 'presence', id: 'm1', online: false }), false)
  assert.equal(outdates(devices, { type: 'presence', id: 'other', online: true }), false)
  assert.equal(outdates(devices, { type: 'up', id: 'm1' }), false)
  assert.equal(outdates(undefined, { type: 'presence', id: 'm1', online: true }), false)
})

test('a listener hears events until it stops', () => {
  const presence = createPresence()
  const heard = []
  const stop = presence.subscribe((event) => heard.push(event.type))
  presence.events({ type: 'devices_changed' })
  stop()
  presence.events({ type: 'devices_changed' })
  assert.deepEqual(heard, ['devices_changed'])
})

test('a lost socket is opened again, once, and after a failure too', async () => {
  const presence = createPresence()
  let opens = 0
  const open = async () => { opens += 1 }
  await presence.keepOpen(open)
  assert.equal(opens, 0, 'a socket that is up is left alone')
  presence.events({ type: 'closed', code: 1006 })
  await presence.keepOpen(async () => { throw new Error('still away') })
  await presence.keepOpen(open)
  await presence.keepOpen(open)
  assert.equal(opens, 1)
})

test('a tab does not take back the seat another tab took', async () => {
  for (const code of [4001, 4003, 4005]) {
    const presence = createPresence()
    presence.events({ type: 'closed', code })
    await presence.keepOpen(async () => assert.fail(`opened after ${code}`))
  }
})

test('the web console listens to the link', () => {
  assert.match(read('peer.js'), /createWebPeer\(\{[^}]*events: presence\.events/)
  assert.match(read('console.jsx'), /onPresence\?\.\(\(event\) => \{\s*if \(outdates\(devicesRef\.current, event\)\) poll\.nudge\(\)/)
})
