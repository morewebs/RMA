import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

const read = (file) => readFileSync(new URL(file, import.meta.url), 'utf8')

test('the Teams switch opens New chat, and team management stays separately reachable', () => {
  for (const file of ['App.jsx', 'web/WebShell.jsx']) {
    const shell = read(file)
    assert.match(shell, /(?:openInFocus|go)\('team-new'\)/)
    assert.match(shell, /<TeamNewChat directory=\{directory\} onManage=\{\(\) => (?:openInFocus|go)\('teams'\)\}/)
    assert.match(shell, /<TeamsView[^\n]*onWorkspace=\{\(\) => (?:openInFocus|go)\('team-new'\)\}/)
    assert.match(shell, /<Sidebar[\s\S]*teamsActive=\{teamsActive\}/)
  }
})

test('team workspace does not consume personal projects, chat rows, or start handlers', () => {
  const sidebar = read('Sidebar.jsx')
  assert.match(sidebar, /teamsActive \? \[\] : phoneCloud/)
  assert.match(sidebar, /if \(teamsActive\) return \[\]\s+return sessionsForMode/)
  assert.match(sidebar, /Team management/)
  const composer = read('TeamNewChat.jsx')
  assert.match(composer, /<textarea[\s\S]*value=\{draft\}/)
  assert.match(composer, /disabled aria-label="Start team chat"/)
  assert.doesNotMatch(composer, /useConsole|composerDrafts|onOpen|onSubmit/)
})

test('management separates members, Apps and role-gated invitations', () => {
  const management = read('TeamsView.jsx')
  assert.match(management, /useState\('members'\)/)
  assert.match(management, /roles.length > 0 && <button[^\n]*section === 'invites'/)
  assert.match(management, /hidden=\{section !== 'invites'\}/)
  assert.match(management, /Back to workspace/)
})
