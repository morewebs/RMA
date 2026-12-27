import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { createDeviceNews, joinedLine, joinedWords } from './new-devices.js'

const read = (name) => readFileSync(new URL(name, import.meta.url), 'utf8')
function memory(start = {}) {
  const kept = new Map(Object.entries(start))
  return { getItem: (key) => kept.get(key) ?? null, setItem: (key, value) => kept.set(key, value), kept }
}
const devices = [{ id: 'desk' }, { id: 'phone' }]

test('the first look is the baseline, and a later start does not move it', () => {
  const store = memory()
  const news = createDeviceNews(() => store)
  assert.equal(news.known('ada'), null)
  news.start('ada', devices)
  news.start('ada', [...devices, { id: 'stranger' }])
  assert.deepEqual(news.known('ada'), ['desk', 'phone'])
  assert.deepEqual(JSON.parse(store.kept.get('openremote-known-devices:ada')), ['desk', 'phone'], 'under the key older versions used')
})

test('a join is told once, also after a restart, and stays new until it is looked at', () => {
  const store = memory()
  const news = createDeviceNews(() => store)
  news.start('ada', devices)
  assert.deepEqual(news.tell('ada', ['stranger']), ['stranger'])
  assert.deepEqual(news.tell('ada', ['stranger', 'tablet']), ['tablet'])
  const later = createDeviceNews(() => store)
  assert.deepEqual(later.tell('ada', ['stranger', 'tablet']), [])
  assert.deepEqual(later.known('ada'), ['desk', 'phone'])
  later.see('ada', ['stranger'])
  assert.deepEqual(later.known('ada'), ['desk', 'phone', 'stranger'])
})

test('a look tells everyone who shows the count, and nothing new tells nobody', () => {
  const news = createDeviceNews(() => memory())
  news.start('ada', devices)
  let heard = 0
  news.subscribe(() => { heard += 1 })
  news.see('ada', ['stranger'])
  news.see('ada', ['stranger'])
  assert.equal(heard, 1)
})

test('without storage it still holds for this window', () => {
  const news = createDeviceNews(() => { throw new Error('blocked') })
  news.start('ada', devices)
  assert.deepEqual(news.known('ada'), ['desk', 'phone'])
})

test('one device is named, several are counted', () => {
  assert.equal(joinedWords([{ name: 'Pixel 9' }]).title, 'Pixel 9 joined your account')
  assert.equal(joinedWords([{}, {}]).title, '2 devices joined your account')
  assert.match(joinedLine(1), /^1 device joined/)
})

test('both pages of devices settle what they list, and the sidebar only counts', () => {
  for (const page of ['./MachinesView.jsx', './web/WorkspaceDevices.jsx']) assert.match(read(page), /useJoined\(\{ cloud, devices, thisDevice \}\)/)
  assert.match(read('./Sidebar.jsx'), /<MachinesBadge \/>/)
  assert.doesNotMatch(read('./MachinesBadge.jsx'), /deviceNews|useJoined/)
})
