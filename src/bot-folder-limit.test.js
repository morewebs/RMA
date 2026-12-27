import assert from 'node:assert/strict'
import test from 'node:test'
import { FOLDER_LIMIT, FOLDER_LIMIT_DETAIL, folderLimit } from './bot-folder-limit.js'

const app = (folder_limit) => ({ id: 'x', honors: { attachments: true, folder_limit } })

test('the folder limit is offered only where the daemon says it holds', () => {
  assert.deepEqual(folderLimit({}, app(true), 'Codex'), { on: false, offer: true, stops: false, detail: FOLDER_LIMIT_DETAIL })
  assert.deepEqual(folderLimit({ isolated_computer: true }, app(true), 'Codex'), { on: true, offer: true, stops: false, detail: FOLDER_LIMIT_DETAIL })
  assert.equal(folderLimit({}, app(false), 'Claude Code').offer, false)
  assert.equal(folderLimit({}, app(true), 'Codex', true).offer, false)
})

test('a limited bot whose App cannot hold it is said not to run', () => {
  const claude = folderLimit({ isolated_computer: true }, app(false), 'Claude Code')
  assert.equal(claude.stops, true)
  assert.match(claude.detail, /won't run: Claude Code can't be kept to a folder/)
  assert.match(folderLimit({ isolated_computer: true }, app(true), 'Codex', true).detail, /An agent on a server can't/)
})

test('nothing is claimed of an App that has not said', () => {
  for (const row of [undefined, null, {}, { honors: {} }, { honors: { attachments: true } }]) {
    const limit = folderLimit({ isolated_computer: true }, row, 'Codex')
    assert.equal(limit.offer || limit.stops, false)
    assert.match(limit.detail, /Update RMA/)
  }
})

test('the words claim no more than is held', () => {
  assert.match(FOLDER_LIMIT_DETAIL, /change files only in the folder it works in/)
  assert.match(FOLDER_LIMIT_DETAIL, /can still read other files/)
  assert.match(FOLDER_LIMIT_DETAIL, /no internet/)
  assert.match(FOLDER_LIMIT_DETAIL, /without asking/)
  assert.doesNotMatch(FOLDER_LIMIT + FOLDER_LIMIT_DETAIL, /safe|secure|isolated|harness|\u2014/i)
})
