import assert from 'node:assert/strict'
import test from 'node:test'
import { createBoardDrafts, stillAbout } from './board-draft.js'
import { createDraftStore } from './composer-drafts.js'

function memory() {
  const map = new Map()
  return {
    get length() { return map.size },
    key: (i) => [...map.keys()][i] ?? null,
    getItem: (key) => map.get(key) ?? null,
    setItem: (key, value) => map.set(key, String(value)),
    removeItem: (key) => map.delete(key),
  }
}
function desk(storage = memory()) {
  const links = []
  const drafts = createDraftStore(storage)
  return { links, drafts, storage, board: createBoardDrafts({ drafts, storage, link: (...args) => links.push(args) }) }
}
const later = () => new Promise((resolve) => setTimeout(resolve, 5))

test('a chat sent from the card text is linked once', () => {
  const { links, drafts, board } = desk()
  board.start('new', 't1', 'Fix the date parser')
  drafts.write('new', 'Fix the date parser and add a test')
  drafts.write('new', '')
  board.opened('new', 'c1')
  board.opened('new', 'c2')
  assert.deepEqual(links, [['t1', 'c1']])
})

test('an emptied or rewritten draft leaves the card alone', async () => {
  const { links, drafts, board } = desk()
  board.start('new', 't1', 'Fix the date parser')
  drafts.write('new', '')
  await later()
  board.opened('new', 'c1')
  board.start('new', 't1', 'Fix the date parser')
  drafts.write('new', 'What is the weather like?')
  drafts.write('new', '')
  board.opened('new', 'c2')
  assert.deepEqual(links, [])
  assert.equal(stillAbout('Corrige el analizador', 'Corrige el analizador de fechas'), true)
})

test('a second card replaces an untouched first one and keeps typed words', () => {
  const { links, drafts, board } = desk()
  board.start('new', 't1', 'First task')
  board.start('new', 't2', 'Second task')
  assert.equal(drafts.read('new'), 'Second task')
  drafts.write('new', 'My own words')
  board.start('new', 't1', 'First task')
  assert.equal(drafts.read('new'), 'My own words\n\nFirst task')
  board.opened('new', 'c1')
  assert.deepEqual(links, [['t1', 'c1']])
})

test('the card is still followed after a reload', async () => {
  const before = desk()
  before.board.start('new', 't1', 'Fix the date parser')
  const after = desk(before.storage)
  after.drafts.write('new', '')
  await later()
  after.board.opened('new', 'c1')
  assert.deepEqual(after.links, [])
})
