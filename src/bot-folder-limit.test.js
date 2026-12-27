import assert from 'node:assert/strict'
import test from 'node:test'
import { FOLDER_LIMIT, FOLDER_LIMIT_DETAIL, folderLimit, groupLimit, limitNotice } from './bot-folder-limit.js'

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

test('a bot limited before the limit did anything is asked about once', () => {
  const config = { name: 'Notes', isolated_computer: true }
  const codex = limitNotice(config, app(true), 'Codex')
  assert.equal(codex.title, 'Notes is now kept to its folder')
  assert.match(codex.copy, /no internet, web search, Git commits, plugins or browser/)
  assert.match(limitNotice(config, app(true), 'Codex', false, true).copy, /The whole group is limited too, and runs only on Codex\.$/)
  const claude = limitNotice(config, app(false), 'Claude Code')
  assert.equal(claude.title, "Notes won't run for now")
  assert.match(claude.copy, /Claude Code can't be kept to a folder, so the bot won't run until/)
  assert.match(limitNotice(config, app(true), 'Codex', true).copy, /An agent on a server can't/)
  assert.equal(limitNotice({ ...config, folder_limit_answered: true }, app(true), 'Codex'), null)
  assert.equal(limitNotice({ ...config, isolated_computer: false }, app(true), 'Codex'), null)
  // An older RMA there has no limit to speak of.
  assert.equal(limitNotice(config, { honors: {} }, 'Codex'), null)
})

test('a group says which of its bots limits it', () => {
  const member = (name, isolated_computer) => ({ config: { name, isolated_computer } })
  assert.equal(groupLimit([member('Ada', false), member('Bo', false)]), null)
  assert.match(groupLimit([member('Ada', false), member('Bo', true)]), /^Bo is kept to its folder, so this whole group is, and it runs only on Codex\. .*open Bo/)
  assert.match(groupLimit([member('Ada', true), member('Bo', true), member('Cy', true)]), /^Ada, Bo and Cy are kept to their folder/)
})

test('the words claim no more than is held', () => {
  assert.match(FOLDER_LIMIT_DETAIL, /change files only in the folder it works in/)
  assert.match(FOLDER_LIMIT_DETAIL, /can still read other files/)
  assert.match(FOLDER_LIMIT_DETAIL, /no internet, and web search, Git commits, plugins and the browser are off/)
  assert.match(FOLDER_LIMIT_DETAIL, /Commands run without asking; RMA's own tools may still ask/)
  assert.match(FOLDER_LIMIT_DETAIL, /files it writes can run later, when you or another program use them/)
  assert.doesNotMatch(FOLDER_LIMIT + FOLDER_LIMIT_DETAIL, /safe|secure|isolated|harness|\u2014/i)
})
