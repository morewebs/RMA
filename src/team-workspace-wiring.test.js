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

test('Teams is chosen in the switch at the top of the sidebar, never in the footer', () => {
  const sidebar = read('Sidebar.jsx')
  assert.doesNotMatch(sidebar, /teamsActive|offersTeams|Team management/)
  // There from the first paint for anyone not paired, so the switch never
  // grows a column when the team list arrives; chosen while the page is open.
  assert.match(sidebar, /\.\.\.\(!paired \? \[\['teams', 'Teams', UsersThree\]\] : \[\]\)/)
  assert.match(sidebar, /const selectedMode = active === 'teams' \? 'teams' : mode/)
  assert.match(sidebar, /\{dot && <span className="mode-dot" aria-hidden="true" \/>\}/)
  assert.doesNotMatch(sidebar, /<SidebarFooter[^>]*teamOffers/)
  const footer = read('SidebarFooter.jsx')
  assert.doesNotMatch(footer, /UsersThree|TeamsShortcut|teamOffers|onSelect\('teams'\)/)
  // Teams is a page, not a connection mode: it returns before it could be kept.
  const app = read('App.jsx')
  assert.match(app, /if \(next === 'teams'\) \{\s*setBrowserOpen\(false\)\s*openInFocus\('teams'\)[\s\S]*?return\s*\}\s*const fromTeams[^\n]*\n\s*keepMode\(next\)/)
  assert.match(app, /if \(paneCount\(layout\) === 1 \|\| fromTeams\)/)
  const web = read('web/WebShell.jsx')
  assert.match(web, /onMode=\{\(next\) => \{\s*if \(next === 'teams'\) select\('teams'\)\s*else if \(sidebarActive === 'teams'\) select\('new'\)/)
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
