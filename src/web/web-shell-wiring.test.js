// The web console's shell, wired: the desktop views, Cloud only, no Tauri and
// no second renderer. Source text, like the repo's other wiring checks.

import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

const read = (file) => readFileSync(new URL(file, import.meta.url), 'utf8')

test('the web entry mounts the desktop shell, not the old web-only view', () => {
  const main = read('../web-main.jsx')
  assert.match(main, /import WebShell, \{ preloadWebShell \} from '\.\/web\/LazyWebShell\.jsx'/)
  assert.match(main, /<WebShell/)
  assert.doesNotMatch(main, /DeviceView/)
  assert.match(read('LazyWebShell.jsx'), /import\('\.\/WebShell\.jsx'\)/)
})

test('the shell reuses the desktop sidebar, New chat and chat view', () => {
  const shell = read('WebShell.jsx')
  assert.match(shell, /import Sidebar from '\.\.\/Sidebar\.jsx'/)
  assert.match(shell, /import NewChat from '\.\.\/NewChat\.jsx'/)
  assert.match(shell, /import ChatView from '\.\.\/ChatView\.jsx'/)
  assert.match(shell, /mode="cloud"/)
  assert.match(shell, /machinesOnly/)
  assert.match(shell, /watchChats/)
  assert.doesNotMatch(shell, /from '\.\.\/TitleBar\.jsx'/)
  assert.doesNotMatch(shell, /@tauri-apps/)
})

test('the web provider shares the desktop console context', () => {
  const provider = read('console.jsx')
  assert.match(provider, /ConsoleContext/)
  assert.match(provider, /from '\.\.\/state\/console\.jsx'/)
  assert.match(provider, /WebConsoleProvider/)
})

test('the reused views know they are on the web', () => {
  const sidebar = read('../Sidebar.jsx')
  assert.match(sidebar, /web = false/)
  assert.match(sidebar, /!web/)
  const chat = read('../ChatView.jsx')
  assert.match(chat, /web = false/)
  const compose = read('../NewChat.jsx')
  assert.match(compose, /machinesOnly = false/)
  assert.match(compose, /defaultTarget = null/)
})

test('narrow browsers reuse the native phone layout without becoming a native app', () => {
  const shell = read('WebShell.jsx')
  assert.match(shell, /usePhoneDrawer\(frameRef, \{\s*enabled: phone\b/)
  assert.match(shell, /<PhoneHeader\b/)
  assert.match(shell, /<PhoneLayoutContext\.Provider value=\{phone\}>/)
  assert.match(shell, /className="app-sheet"/)
  assert.match(shell, /inert=\{phone && sidebarOpen\}/)
  assert.match(read('../NewChat.jsx'), /phone \? ' is-phone'/)
  assert.match(read('../ChatView.jsx'), /const compactControls = phone \|\| narrowComposer/)
  assert.match(read('../phone-layout.js'), /return isMobile \|\| narrowWeb/)
  assert.doesNotMatch(read('../platform.js'), /matchMedia/)
})


test('dashboard drafts stay in the dashboard account scope', () => {
  assert.match(read('../web-main.jsx'), /composerScope=\{embeddedAccount \?/)
  const shell = read('WebShell.jsx')
  assert.match(shell, /composerScope=\{scopedComposer\}/)
  assert.match(shell, /const scopedComposer = activeScope \?/)
  assert.match(shell, /composerScope=\{scope\}/)
  assert.match(shell, /scopedComposerKey\('new', composerScope\)/)
})

test('the web shell wires desktop plugins, workspace tools, split panes, and modals', () => {
  const shell = read('WebShell.jsx')
  for (const symbol of [
    'PluginProvider',
    'PluginsView',
    'PluginView',
    'AutomationsView',
    'BotsView',
    'SkillsView',
    'IssuesView',
    'BoardView',
    'MachinesView',
    'WebAccountView',
    'WebSettingsView',
    'MetricsView',
    'SplitArea',
    'openChatMenu',
    'RenameChatModal',
    'HarnessManagerModal',
    'ShortcutSheet',
    'LeadWorkersModal',
    'ViewPopup',
  ]) {
    assert.match(shell, new RegExp(`\\b${symbol}\\b`), `WebShell wires ${symbol}`)
  }
})

test('the web entry and shell share one full-window loading screen without stacked pane spinners', () => {
  const main = read('../web-main.jsx')
  assert.match(main, /import WebLoadingScreen from '\.\/web\/WebLoadingScreen\.jsx'/)
  assert.match(main, /<WebLoadingScreen/)
  assert.doesNotMatch(main, /<Splash\s*\/>/, 'no fixed splash hold over the web loading screen')

  const shell = read('WebShell.jsx')
  assert.match(shell, /import WebLoadingScreen from '\.\/WebLoadingScreen\.jsx'/)
  assert.match(shell, /if \(boot\.screen\)/)
  assert.doesNotMatch(shell, /Connecting to your chats\.\.\./, 'no stacked chats spinner above pane content')

  const screen = read('WebLoadingScreen.jsx')
  assert.match(screen, /className="pv"/, 'machine name respects privacy mode')
  assert.doesNotMatch(screen, /\bharness\b/i)
  assert.doesNotMatch(screen, /web-boot-progress/, 'no progress bar on the loading screen')
  assert.doesNotMatch(screen, /web-boot-status/, 'no redundant subtitle on the loading screen')
  assert.doesNotMatch(screen, /Switch machine/, 'unified boot screen does not frame RMA as a device picker')
  assert.match(screen, /data-visible=\{slow \? 'true' : 'false'\}/, 'slow-boot slot stays anchored and transitions smoothly')

  const css = read('loading.css')
  assert.match(css, /@media \(prefers-reduced-motion: no-preference\)/)
  assert.match(css, /html:not\(\[data-reduce-motion\]\) \.web-boot-spinner/)
  assert.match(css, /html:not\(\[data-reduce-motion\]\) \.web-boot-slow/)
  assert.match(css, /html:not\(\[data-reduce-motion\]\) \.web-loading-spinner/)
  assert.doesNotMatch(css, /web-boot-dot-pulse/, 'SplashMark stays static instead of pulsing')
  assert.doesNotMatch(css, /radial-gradient/, 'flat workspace canvas without decorative spotlight')
  for (const file of ['boot-state.js', 'WebLoadingScreen.jsx', 'LoadingStatus.jsx', 'loading.css']) {
    const text = read(file)
    assert.equal(text.includes('\u2014'), false, `em dash found in ${file}`)
    assert.equal(text.includes('\u2013'), false, `en dash found in ${file}`)
  }
})

test('a chat read before keeps up with its status on every summary poll', () => {
  // The rules are sync-view.js's, tested there: this pins that the provider
  // uses them, so a worker's row cannot freeze at the status it was first
  // read with.
  const provider = read('console.jsx')
  assert.match(provider, /if \(cached\) return refreshedSession\(cached, row\)\r?\n\s*return row\.harness \? syncedSession\(row\) : \{ \.\.\.syncedSession\(row\), detailsPending: true \}/)
  assert.match(provider, /staleSummaryRows\(rows, \{/)
  assert.match(provider, /foldPage\(before, row, events,/)
})

test('a busy list does not read every log it lists on every poll', () => {
  // The limits are sync-view.js's: this pins that the provider hands it the
  // rows an open chat already reads and when each row was last read, and
  // that an open chat's own pages fold into its row.
  const provider = read('console.jsx')
  assert.match(provider, /watched: \(row\) => chatPolls\.current\.has\(row\.id\)/)
  assert.match(provider, /readAt: rowReadAt\.current/)
  assert.doesNotMatch(provider, /staleSummaryRows\(rows, \{[^}]*limit: 12/, 'the stale reads keep their own small cap')
  assert.match(provider, /foldIntoRow\(\{ id, executor: chat\.executor/)
})

test('the address names the open chat, so a reload comes back to it', () => {
  const shell = read('WebShell.jsx')
  // Not before the address the page was opened with is answered, and never on a
  // paired phone, whose address carries its invite.
  assert.match(shell, /if \(paired \|\| linked\) return\s+if \(isBotsView\(view\) \|\| isChatView\(view\)\) replaceViewHash\(`#\$\{view\}`\)/)
  assert.match(shell, /isChatView\(location\.hash\.slice\(1\)\)\) replaceViewHash\(location\.pathname \+ location\.search\)/)
  // It is replaced, not pushed: Back and Forward stay as they were.
  assert.doesNotMatch(shell, /history\.pushState|location\.hash = /)
})
