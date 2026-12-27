import assert from 'node:assert/strict'
import test from 'node:test'
import { rankSearchRows, scopeSearchRows, searchSettingRows, searchViewRows, searchWorkspaceRows } from './app-search.js'

test('exact chat names beat a view with the same name', () => {
  const view = searchViewRows(['settings'])[0]
  const chat = { name: 'Settings', section: 'Chats' }
  assert.deepEqual(rankSearchRows(' SETTINGS ', [view, chat]), [chat, view])
})

test('search finds an app surface by alias, a browser tab by URL, and a chat by two fields', () => {
  const views = searchViewRows(['board', 'issues'])
  const tab = { name: 'Inbox', sub: 'https://mail.example.test/inbox', section: 'Browser' }
  const chat = { name: 'Release notes', sub: 'Codex', section: 'Chats' }
  const rows = [...views, tab, chat]
  assert.equal(rankSearchRows('kanban', rows)[0].run.view, 'board')
  assert.equal(rankSearchRows('pull requests', rows)[0].run.view, 'issues')
  assert.equal(rankSearchRows('mail.example.test', rows)[0], tab)
  assert.equal(rankSearchRows('codex release', rows)[0], chat)
  assert.deepEqual(rankSearchRows('xyzzy', rows), [])
})

test('settings link to their exact row and respect the shell that can display them', () => {
  for (const shell of [{}, { mobile: true }, { web: true }, { web: true, paired: true }]) {
    const hit = rankSearchRows('inline sidebar search', searchSettingRows(shell))[0]
    assert.deepEqual(hit.run.setting, { section: 'sidebar', key: 'appearance-sidebar-search' })
    assert.ok(!searchSettingRows(shell).some(({ run }) => run.setting.key === 'browser-search'))
  }
  assert.ok(searchSettingRows({ web: true }).some(({ run }) => run.setting.section === 'plugins'))
  assert.ok(!searchSettingRows({ web: true, paired: true }).some(({ run }) => run.setting.section === 'plugins'))
  assert.ok(searchSettingRows({ mobile: true }).some(({ run }) => run.setting.section === 'plugins'))
  assert.ok(searchSettingRows({ browser: true }).some(({ run }) => run.setting.key === 'browser-search'))
  // A row its page draws only in the desktop app is offered only there.
  const offers = (shell, key) => searchSettingRows(shell).some(({ run }) => run.setting.key === key)
  for (const key of ['startup-launch', 'models-connect', 'daemon-restart']) {
    assert.ok(offers({}, key), key)
    assert.ok(!offers({ mobile: true }, key) && !offers({ web: true }, key), key)
  }
  // One that only a phone has is offered only there.
  assert.ok(offers({ mobile: true }, 'appearance-lock'))
  assert.ok(!offers({}, 'appearance-lock') && !offers({ web: true }, 'appearance-lock'))
  // One the desktop and the phone app share is not in a browser.
  assert.ok(offers({}, 'notify-system') && offers({ mobile: true }, 'notify-system') && !offers({ web: true }, 'notify-system'))
  const [archived] = rankSearchRows('old kiosk test', searchSettingRows({
    archived: [{ id: 'old-1', title: 'Old kiosk test', harness: 'codex' }],
  }))
  assert.equal(archived.section, 'Archived chats')
  assert.equal(archived.veiled, true)
  assert.equal(archived.run.setting.key, 'archived-old-1')
})

test('catalog results open records and do not run or change them', () => {
  const rows = searchWorkspaceRows({
    tasks: [{ id: 'draft-1', title: 'Tender draft' }],
    bots: [{ config: { id: 'support', name: 'Triage bot', handle: 'triage' } }],
    skills: [{ id: 'review', name: 'Review code', description: 'Follow the release checklist' }],
    rules: [{ id: 'rule-1', name: 'Nightly checks', enabled: false }],
  })
  const [rule] = rankSearchRows('nightly checks', rows)
  assert.deepEqual(rule.run, { view: 'automations', record: 'rule-1' })
  assert.equal(rankSearchRows('release checklist', rows)[0].run.view, 'skills')
  assert.equal(rankSearchRows('@triage', rows)[0].run.record, 'support')
  assert.equal(rankSearchRows('tender draft', rows)[0].run.view, 'board')
})

test('scopes narrow the same catalog without changing result destinations', () => {
  const views = searchViewRows(['settings', 'board'])
  const settings = searchSettingRows({ web: true })
  const rows = [...views, ...settings]
  assert.deepEqual(scopeSearchRows('workspace', rows), views)
  assert.deepEqual(scopeSearchRows('settings', rows), settings)
  assert.deepEqual(scopeSearchRows('chats', rows), [])
  assert.equal(scopeSearchRows('all', rows), rows)
})

test('letters that only follow each other find nothing, and words rank by where they stand', () => {
  const row = (name, terms) => ({ name, terms, section: 'Actions' })
  const names = (typed, rows) => rankSearchRows(typed, rows).map(({ name }) => name)
  assert.deepEqual(names('foot', [
    row('Saved shortcut for an action this build no longer has'),
    row('Barefoot'), row('The footer'), row('Go on foot'), row('Foot'), row('Shoes', ['foot']),
  ]), ['Foot', 'Go on foot', 'The footer', 'Shoes', 'Barefoot'])
  assert.deepEqual(names('كتاب', [row('معرفی یک کتاب')]), ['معرفی یک کتاب'])
})

test('a shortcut whose action is gone is not offered', () => {
  assert.ok(!searchSettingRows().some(({ key }) => key === 'setting:keyboard-stale'))
})
