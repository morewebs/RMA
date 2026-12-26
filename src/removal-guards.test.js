// The in-flight guard the MCP removal gained, and the rule
// trash's label. Each of these is a source-text rule because the panes need a
// renderer this suite does not have; the behaviour they pin is one press at a
// time, and a second press saying what it is doing.

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import { signOutNote } from './cloud.js'

const source = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')

for (const [file, row] of [
  ['McpServersSection.jsx', 'p'],
]) {
  test(`${file}: one removal at a time, and the button says so`, () => {
    const pane = source(file)
    assert.match(pane, /const \[removing, setRemoving\] = useState\(null\)/)
    // The claim is a plain lock set inside the press, not the state: a second
    // press in the same frame reads the pre-render state and would pass a
    // state guard twice (see removal-lock.test.js for that case).
    assert.match(pane, /createRemovalLock\(\)/)
    assert.match(pane, /if \(!lockRef\.current\.claim\(id\)\) return/)
    assert.match(pane, /setRemoving\(id\)/)
    assert.match(pane, /finally \{\s*\n\s*lockRef\.current\.release\(\)\s*\n\s*setRemoving\(null\)/)
    // Every armed press is disabled while any removal runs, so no button looks
    // live and then answers nothing.
    assert.match(pane, /disabled=\{removing != null\}/)
    assert.match(pane, new RegExp(`removing === ${row}\\.id \\? "Removing…" :`))
  })
}

test('the armed labels carry what goes with the record', () => {
  assert.match(source('models/ConnectionEditor.jsx'), /Its key is deleted from this machine/)
  assert.match(source('McpServersSection.jsx'), /Remove it and its launch command/)
})

test('the rule trash says the schedule goes with the rule', () => {
  const view = source('AutomationRule.jsx')
  assert.match(view, /Remove it and its schedule/)
  assert.match(view, /The rule and its schedule go, and there is no undo/)
})

test('the armed project row carries its promise as a visible line', () => {
  const side = source('Sidebar.jsx')
  assert.match(side, /className="sb-unregister-note"/)
  assert.match(side, /Its chats move to Chats\. The folder on disk is not touched\./)
  // The tooltip stays, as the hover repeat rather than the only home.
  assert.match(side, /title="Remove this project from the list\. Its chats move to Chats; the folder on disk is not touched\."/)
  assert.match(source('sidebar.css'), /\.sb-unregister-note \{/)
})
// ---- the four Settings rows that destroy something ----

const settings = ['Projects', 'Diagnostics', 'Account', 'Keyboard', 'Archived']
  .map((page) => source(`settings-pages/${page}.jsx`)).join('\n')

test('Settings: unregistering a project carries the same promise as the sidebar, safe answer first', () => {
  assert.match(settings, /The project goes; its chats move to Chats and the folder on disk is never touched\./)
  // Keep is offered before the press that removes.
  assert.ok(
    settings.indexOf('>Keep<') < settings.indexOf('Remove it'),
    'the safe answer comes first in the armed pair',
  )
})

test('Settings: forgetting the daemon says what is forgotten and puts Cancel first', () => {
  assert.match(settings, /The saved address and token are forgotten; your chats, plugins and settings stay\./)
  assert.ok(
    settings.indexOf('setConfirmDisconnect(false)}>Cancel</button>') <
      settings.indexOf('onClick={disconnect}>Forget</button>'),
    'Cancel comes before Forget',
  )
})

test('Settings: signing out puts Cancel first and says what stays', () => {
  // Settings > Account signs out through the shared row, so there is one confirm.
  const row = source('CloudStateRow.jsx')
  assert.match(settings, /<CloudStateRow /)
  assert.doesNotMatch(settings, /signOutCloud/)
  assert.match(row, /onClick=\{\(\) => setConfirmSignOut\(false\)\}>\s*Cancel\s*<\/button>\s*<button[^>]*onClick=\{signOut\}[^>]*>\s*Sign out\s*</, 'Cancel comes before Sign out')
  assert.match(row, /signOutNote\(/)
  assert.match(signOutNote('computer'), /Synced chats stay on this computer/)
  assert.match(signOutNote('phone', true), /Synced chats stay on this phone.*drafts.*deleted/)
  assert.doesNotMatch(signOutNote('phone'), /deleted/)
  assert.match(signOutNote('browser'), /all of its products in this browser/)
})

test('Settings: Reset every shortcut is one press and says what it clears', () => {
  assert.match(settings, />\s*Reset every shortcut\s*</)
  // The title is one sentence now: the old "Nothing else changes." was the
  // second sentence in a tooltip slot that holds one.
  assert.match(settings, /Puts every key back to its default and touches nothing else\./)
  // One press is right for a key: no armed row or modal around the reset.
  assert.doesNotMatch(settings, /confirmReset/)
})

test('Settings: the archived Delete goes through the chat delete dialog', () => {
  // A chat delete is the un-undoable one, so it is the family's confirm, not a
  // press on the row.
  assert.match(settings, /onClick=\{\(\) => deletion\.ask\(/)
  assert.match(settings, /\{deletion\.modal\}/)
})
test('every place that deletes a chat asks through the one dialog', () => {
  const hook = source('useDeleteChat.jsx')
  assert.match(hook, /<DeleteChatModal chat=\{asking\.chat\}/)
  // A lead's question names its workers, so it is asked there instead.
  assert.match(hook, /if \(descendantsOf\(sessions, chat\.id\)\.length === 0\) setAsking\(\{ chat \}\)/)
  // "Never mind" leaves the chat on the screen.
  assert.match(hook, /if \(await deleteChat\(id\)\) requestApp\('leave-chat', \{ chatId: id \}\)/)
  for (const file of ['Sidebar.jsx', 'ChatHeader.jsx', 'settings-pages/Archived.jsx']) {
    assert.match(source(file), /useDeleteChat\(\)/, file)
    assert.doesNotMatch(source(file), /deleteChat\(/, file)
  }
})
test('deleting a chat that is not synced says what goes and what stays', () => {
  const modal = source('DeleteChatModal.jsx')
  assert.match(modal, /RMA&apos;s copy of <strong className="pv">\{title\}<\/strong> is deleted from this computer/)
  assert.match(modal, /own history and your project&apos;s files stay/)
  assert.match(modal, /isActive\(chat\.status\) && [^\n]*it is stopped first/)
})
test('the chat delete says when the other devices learn of it', () => {
  const modal = source('DeleteChatModal.jsx')
  assert.match(modal, /is deleted here\. Any other device it is synced to\s+deletes its copy the next time it connects\./)
  assert.match(modal, /The files it changed on disk stay where they\s+are\./)
})

test('the sync mark promises the setting, not a delivery', () => {
  const side = source('Sidebar.jsx')
  assert.match(side, /aria-label="Syncs to your devices"/)
  assert.doesNotMatch(side, /aria-label="Synced to your devices"/)
})

test('Escape keeps: an armed row is disarmed by the key, in every pane that uses the hook', () => {
  // The rule is one line ("the first press arms, the second press does it, and
  // Escape or a click elsewhere keeps") and four panes were not doing it: the
  // armed control took the focus and answered no key, so the only way out was
  // to click something else. The listener lives in the shared hook, which is
  // what makes it true for all four at once.
  const hook = source('use-armed-row.js')
  assert.match(hook, /addEventListener\('keydown', onKeyDown\)/, 'the armed control listens')
  assert.match(hook, /if \(event\.key !== 'Escape'\) return/, 'only Escape is taken')
  assert.match(hook, /event\.stopPropagation\(\)/, 'and it does not also reach a dialog underneath')
  assert.match(hook, /setArmed\(\(\) => clearRow\(\)\)/, 'the arm goes, nothing is removed')
  assert.match(hook, /removeEventListener\('keydown', keyed\.current\.onKeyDown\)/, 'and the listener is detached with the control')
  for (const pane of ['PluginsView.jsx', 'AutomationRule.jsx', 'McpServersSection.jsx']) {
    const file = source(pane)
    assert.match(file, /useArmedRow\(/, `${pane} uses the shared hook`)
    assert.match(file, /ref=\{armWatch\.buttonRef\}|buttonRef=\{armWatch\.buttonRef\}/, `${pane} puts the hook on its armed control`)
  }
})

test('a saved setup is renamed and deleted from its own action menu', () => {
  // The chip no longer carries separate star and delete controls. Its
  // three-dots button opens the shared menu, where each action names itself
  // and only the Delete item is marked as destructive.
  const newChat = source('NewChat.jsx')
  assert.match(newChat, /<ContextMenu\s+anchor=\{presetMenu\.anchor\}/, 'the chip uses the shared action menu')
  assert.match(newChat, /label: 'Rename setup'/)
  assert.match(newChat, /label: 'Delete setup',\s*icon: <TrashSimple[^\n]+,\s*danger: true,\s*onSelect: \(\) => deletePreset\(preset\.id\)/)
  assert.doesNotMatch(newChat, /nc-preset-star|nc-preset-x/, 'no inline star or delete controls remain')
})
