import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { aroundMenu, chatMenu, newTitleRow } from './chat-menu.js'
import { hostChatMenu, openChatActions, openChatMenu } from './chat-menu-host.js'

const read = (name) => readFileSync(new URL(name, import.meta.url), 'utf8')
const ids = (actions) => chatMenu(actions).map((item) => item.id ?? '|')

test('the list keeps its order and drops what a place cannot do, without empty separators', () => {
  const run = { onSelect() {} }
  assert.deepEqual(ids({ delete: run, archive: run, copy: run, rename: run, popout: run }),
    ['popout', 'rename', '|', 'copy', '|', 'archive', 'delete'])
  assert.deepEqual(ids({ rename: null, move: false, details: run }), ['details'])
  assert.deepEqual(ids({ archive: run, share: run, copy: run }), ['copy', '|', 'share', 'archive'])
  assert.deepEqual(ids({}), [])
})

test('Move to Cloud sits beside Move to project and the sidebar supplies it without a mounted header', () => {
  const rows = chatMenu({ move: {}, sync: {}, archive: {} })
  assert.deepEqual(rows.map((row) => row.label), ['Move to project', 'Move to Cloud', undefined, 'Archive'])
  assert.match(read('./Sidebar.jsx'), /sync: rights\.sync && \(openChatActions\(row\.id\)\.sync \?\? syncing\.menuItem\(row\)\)/)
  assert.match(read('./ChatHeader.jsx'), /sync: rights\.sync && syncing\.menuItem/)
  assert.match(read('./useSyncChat.jsx'), /await syncChat\(chat\.id\)/)
  assert.doesNotMatch(read('./useSyncChat.jsx'), /localPlan|planAccount/)
  assert.match(read('./ChatView.jsx'), /cloudReady=\{cloudReady\}/)
})

test('Move to another machine is in both menus, and one that is on its way takes no words', () => {
  assert.deepEqual(chatMenu({ leave: {}, move: {} }).map((row) => row.label), ['Move to project', 'Move to another machine'])
  assert.match(read('./Sidebar.jsx'), /leave: rights\.move && moveAway\(row\)/)
  assert.match(read('./ChatHeader.jsx'), /leave: rights\.move && moveAway\(/)
  assert.match(read('./ChatMenu.jsx'), /leave: \w+/)
  assert.match(read('./ChatView.jsx'), /const canCompose = !leaves && /)
  assert.match(read('./ChatView.jsx'), /hidden=\{bot\?\.deleted \|\| leaves/)
  for (const shell of ['./App.jsx', './web/WebShell.jsx']) assert.match(read(shell), /<MoveWatcher \/>/)
})

test('a row brings its own action, and its own words where they differ', () => {
  const seen = []
  const [refresh] = chatMenu({ refresh: { label: 'Refreshing chat…', disabled: true, onSelect: () => seen.push('refresh') } })
  assert.equal(refresh.label, 'Refreshing chat…')
  assert.equal(refresh.disabled, true)
  refresh.onSelect()
  assert.deepEqual(seen, ['refresh'])
  const [archive, gone] = chatMenu({ archive: {}, delete: {} })
  assert.equal(archive.danger, undefined)
  assert.deepEqual([gone.label, gone.danger], ['Delete chat', true])
})

test('a new title is asked for under Rename, once at a time', () => {
  const asked = []
  const row = (writing) => chatMenu({ rename: {}, move: {}, 'new-title': newTitleRow(writing, () => asked.push('title')) })[1]
  assert.deepEqual([row(false).id, row(false).label, row(false).disabled], ['new-title', 'Regenerate title', undefined])
  row(false).onSelect()
  assert.deepEqual(asked, ['title'])
  assert.deepEqual([row(true).label, row(true).disabled], ['Writing a title…', true])
})

test('the rows of a place stand around the list, never in it', () => {
  const [a, b, c] = ['a', 'b', 'c'].map((label) => ({ label }))
  assert.deepEqual(aroundMenu([a], [b], [c]), [a, { divider: true }, b, { divider: true }, c])
  assert.deepEqual(aroundMenu([], [b]), [b])
  assert.deepEqual(aroundMenu([a], [], []), [a])
})

test('only an open chat opens its menu, and the last header to take a chat keeps it', () => {
  const opened = []
  const host = (name) => ({ open: (at) => opened.push([name, at.x]), actions: () => ({ details: name }) })
  assert.equal(openChatMenu('one', { x: 1 }), false)
  assert.deepEqual(openChatActions('one'), {})
  const leaveFirst = hostChatMenu('one', host('first'))
  const leaveSecond = hostChatMenu('one', host('second'))
  leaveFirst()
  assert.equal(openChatMenu('one', { x: 2 }), true)
  assert.deepEqual(opened, [['second', 2]])
  assert.deepEqual(openChatActions('one'), { details: 'second' })
  leaveSecond()
  assert.equal(openChatMenu('one', { x: 3 }), false)
})

test('every place draws the one list', () => {
  const header = read('./ChatHeader.jsx')
  assert.match(header, /items=\{aroundMenu\(menuAt\.before \?\? \[\], chatMenuItems\(actions\), menuAt\.after\)\}/)
  for (const shell of ['./App.jsx', './web/WebShell.jsx']) {
    assert.match(read(shell), /openChatMenu\(shown, \{ \.\.\.at, \.\.\.paneRows\(leafId\) \}\)/, shell)
    assert.match(read(shell), /kind === 'leave-chat' && payload\.chatId\) leaveChat\(payload\.chatId\)/, shell)
  }
  assert.match(read('./ChatWindowShell.jsx'), /openChatMenu\(activeChatId, own\)/)
  assert.match(read('./BotConversation.jsx'), /openChatMenu\(chat\.id, \{ \.\.\.at, label: name, \.\.\.rows, onClose: /)
  assert.match(read('./BotConversation.jsx'), /data-chat-menu=\{menuId\}/)
  for (const shell of ['./App.jsx', './web/WebShell.jsx']) assert.match(read(shell), /closest\?\.\('\[data-chat-menu\]'\)/, shell)
  assert.match(read('./Sidebar.jsx'), /chatMenuItems\(\{\s*\.\.\.openChatActions\(row\.id\),/)
  // None of them names a chat's own action again.
  for (const file of ['./App.jsx', './web/WebShell.jsx', './ChatWindowShell.jsx', './BotConversation.jsx', './Sidebar.jsx']) {
    assert.doesNotMatch(read(file), /label: '(?:Delete chat|Archive|Archive chat|Revert turn|Copy conversation|Copy title)'/, file)
  }
})
