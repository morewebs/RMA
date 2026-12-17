import assert from 'node:assert/strict'
import { existsSync, readFileSync } from 'node:fs'
import test from 'node:test'

const read = (file) => readFileSync(new URL(file, import.meta.url), 'utf8')

test('Teams is one page in both shells, with no separate team workspace', () => {
  assert.equal(existsSync(new URL('TeamNewChat.jsx', import.meta.url)), false)
  for (const file of ['App.jsx', 'web/WebShell.jsx']) {
    const shell = read(file)
    assert.doesNotMatch(shell, /team-new|TeamNewChat|teamSurface|teamsActive/)
    assert.match(shell, /<TeamsView[\s\S]*?harnesses=\{[\s\S]*?renderApps=\{/)
    assert.match(shell, /<AppsManager embedded[^>]*initialHarnessId=\{appId\} selectionNonce=\{nonce\}/)
    assert.match(shell, /teamOffers=\{directory\.offers\}/)
  }
})

test('the sidebar has no Teams mode; the footer holds the Teams button', () => {
  const sidebar = read('Sidebar.jsx')
  assert.doesNotMatch(sidebar, /teamsActive|offersTeams|Team management/)
  assert.match(sidebar, /<SidebarFooter[\s\S]*?teamOffers=\{teamOffers\}/)
  const footer = read('SidebarFooter.jsx')
  assert.match(footer, /function TeamsShortcut[\s\S]*?label="Teams"/)
  assert.match(footer, /aria-current=\{open \? 'page' : undefined\}/)
  assert.match(footer, /<TeamsShortcut open=\{active === 'teams'\} offers=\{teamOffers\}/)
})

test('one team page carries People, Apps and Settings', () => {
  const view = read('TeamsView.jsx')
  assert.match(view, /\['people', 'People'\], \['apps', 'Apps'\], \['settings', 'Settings'\]/)
  assert.match(view, /role="tablist"/)
  assert.doesNotMatch(view, /Back to workspace|onWorkspace/)
})

test('only people who can invite see the invite, export and bulk controls', () => {
  const people = read('TeamPeople.jsx')
  const view = read('TeamsView.jsx')
  assert.match(people, /const manager = inviteAs\.length > 0/)
  // The tab row carries People's actions, for owners and admins only.
  assert.match(view, /const manager = myRole === 'owner' \|\| myRole === 'admin'/)
  assert.match(view, /\{detail && manager && tab === 'people' && \(\s*<div className="teams-tab-actions">/)
  assert.match(people, /\{manager && \(\s*<MotionFold open=\{inviting\}>/)
  assert.match(people, /const selectable = \(row\) => manager && !you\(row\)/)
  // Select-all on a big team spans more than one Cloud request.
  assert.match(people, /for \(const part of batchParts\(body\)\) answers\.push\(await request\('PATCH', path \+ '\/members', part\)\)/)
})

test('team App guidance never holds a secret and opens only https links', () => {
  const apps = read('TeamApps.jsx')
  assert.match(apps, /Never paste a key or password here/)
  assert.match(apps, /const link = safeLink\(row\.url\)/)
  assert.match(apps, /renderApps\(\{ appId: focus\?\.app \?\? null, nonce: focus\?\.nonce \?\? 0 \}\)/)
  // Hosts that cannot say which Apps this machine has show no strip and no state.
  assert.match(apps, /const machine = renderApps && Array\.isArray\(harnesses\)/)
})
