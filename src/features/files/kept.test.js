// What stays on this device: where a machine was left, unsaved text, and the
// words about files that go into a message.

import assert from 'node:assert/strict'
import test from 'node:test'
import { aboutFiles, aboutLines, pathFor, roomAfter } from './ask-words.js'
import { createDrafts } from './drafts.js'
import { createFilesMemory, forgetLeft, leftAt } from './memory.js'
import { folderPicker } from './pick-folder.js'

const storage = (start = {}) => {
  const kept = { ...start }
  Object.defineProperties(kept, {
    getItem: { value: (key) => kept[key] ?? null },
    setItem: { value: (key, value) => { kept[key] = String(value) } },
    removeItem: { value: (key) => { delete kept[key] } },
  })
  return kept
}

test('places belong to one account', () => {
  const kept = storage()
  const memory = createFilesMemory(() => kept)
  memory.visit('sam', 'm1', '/srv')
  memory.visit('sam', 'm1', '/etc')
  memory.visit('sam', 'm1', '/srv')
  memory.favour('sam', 'm1', '/srv', true)
  assert.deepEqual(memory.of('sam', 'm1'), { last: '/srv', recent: ['/srv', '/etc'], favourites: ['/srv'] })
  assert.deepEqual(memory.of('kim', 'm1'), { last: null, recent: [], favourites: [] })
  memory.lose('sam', 'm1', '/srv')
  assert.deepEqual(memory.of('sam', 'm1'), { last: null, recent: ['/etc'], favourites: ['/srv'] })
  memory.forget()
  assert.deepEqual(Object.keys(kept), [])
})

test('damaged memory is empty memory', () => {
  const memory = createFilesMemory(() => storage({ 'openremote-files': '{"machines":{"m1":{"recent":[1,"/a"],"last":3}}}' }))
  assert.deepEqual(memory.of(null, 'm1'), { last: null, recent: ['/a'], favourites: [] })
  assert.equal(createFilesMemory(() => { throw new Error('blocked') }).view(null).by, 'name')
})

test('unsaved text outlives the page and goes with the account', () => {
  const kept = storage({ other: '1' })
  createDrafts(() => kept).write('m1', '/a', { content: 'half', stamp: 's' })
  const drafts = createDrafts(() => kept)
  assert.deepEqual(drafts.read('m1', '/a'), { content: 'half', stamp: 's' })
  assert.equal(drafts.read('m2', '/a'), null)
  drafts.forget()
  assert.equal(drafts.read('m1', '/a'), null)
  assert.deepEqual(Object.keys(kept), ['other'])
})

test('a file is named from the chat’s own folder when it is in there', () => {
  assert.equal(pathFor('/srv/shop/src/a.ts', '/srv/shop'), 'src/a.ts')
  assert.equal(pathFor('/etc/hosts', '/srv/shop'), '/etc/hosts')
  assert.equal(pathFor('/srv/shop', '/srv/shop'), '/srv/shop')
  assert.equal(aboutFiles('/srv/shop', [{ name: 'a' }, { name: 'b' }], '/srv/shop'), '- `a`\n- `b`')
  assert.equal(aboutFiles('/srv/shop/src', [], '/srv/shop'), '`src`')
})

test('marked lines keep their own backticks', () => {
  const said = aboutLines({ path: '/srv/shop/a.md', from: 2, to: 4, text: '```js\nx\n```\n' }, '/srv/shop')
  assert.match(said, /^`a\.md[^`]*`\n````\n```js\nx\n```\n````$/)
})

test("a person's own words begin after a space, or below what has lines", () => {
  assert.equal(roomAfter('`src/tax.ts`'), ' ')
  assert.equal(roomAfter('- `a`\n- `b`'), '\n\n')
})

test('a chat finds its files where they were left, until sign-out', () => {
  leftAt('one').path = '/srv/shop'
  assert.equal(leftAt('one').path, '/srv/shop')
  assert.equal(leftAt('two').path, null)
  forgetLeft()
  assert.equal(leftAt('one').path, null)
})

test('the folder picker begins at home and leads up to the disks', async () => {
  const entry = (name, more) => ({ name, folder: true, hidden: false, size: 0, modified_ms: 1, ...more })
  const picker = folderPicker({
    places: async () => [{ kind: 'home', path: 'C:\\Users\\ada' }, { kind: 'disk', path: 'C:\\' }, { kind: 'disk', path: 'D:\\', name: 'Work' }],
    list: async (path) => ({ path, entries: [entry('src'), entry('.git', { hidden: true }), entry('notes.md', { folder: false })] }),
  })
  const home = await picker.fsDirs(null)
  assert.equal(home.path, 'C:\\Users\\ada')
  assert.deepEqual(home.dirs, [{ name: 'src', path: 'C:\\Users\\ada\\src' }])
  const disk = await picker.fsDirs('D:\\')
  const disks = await picker.fsDirs(disk.parent)
  assert.deepEqual(disks.dirs.map((each) => each.path), ['C:\\', 'D:\\'])
  assert.equal(disks.parent, null)
})
