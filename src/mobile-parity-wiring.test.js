// Mobile parity wiring: pins the shell, keyboard, settings, and remote-machine
// scope hooks that give RMA Mobile (Android) full parity with Desktop.

import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

const read = (file) => readFileSync(new URL(file, import.meta.url), 'utf8')

test('App.jsx unlocks Cloud workspace views, App accounts, PhoneLayoutContext, and MobileMachineScope on mobile', () => {
  const app = read('./App.jsx')
  // No view belongs to one mode: opening Machines never moves the person to Cloud.
  assert.doesNotMatch(app, /OTHER_MODE|keepMode\(needs\)/)
  // Account is a page of Settings, with its ways on to Teams, Machines and Apps.
  assert.match(app, /view === 'settings' \|\| view === 'account' \? \(\s*wrapMobileSettings\(\s*<SettingsView[\s\S]{0,200}?onOpenTeams=\{\(\) => openInFocus\('teams'\)\}\s*onOpenMachines=\{\(\) => goView\('machines'\)\}/)
  assert.match(app, /<PhoneLayoutContext\.Provider value=\{isMobile \|\| narrow\}>/)
  assert.match(read('./settings-pages/Account.jsx'), /onClick=\{\(\) => open\('harnesses'\)\}>Open Apps</)
  assert.match(app, /<MobileMachineScope[\s\S]*?<PluginsView \/>/)
  assert.match(app, /<MobileMachineScope[\s\S]*?<AutomationsView/)
  assert.match(app, /<MobileMachineScope[\s\S]*?<SkillsView/)
  assert.match(app, /<MobileMachineScope[\s\S]*?\{botsView\}/)
  assert.match(app, /<MobileMachineScope[\s\S]*?\{issuesView\}/)
  assert.match(app, /<MobilePluginSettings/)
  assert.match(app, /capabilitiesFor\(record\.executor\)/)
})

test('keyboard.jsx registers palette sources and hardware shortcuts on mobile', () => {
  const kb = read('./keyboard.jsx')
  assert.doesNotMatch(kb, /if \(isMobile\) return\s+const onKey/)
  assert.doesNotMatch(kb, /if \(isMobile \|\| !stable\.current\) return/)
})

test('NewChat guards addProjectOpen against missing or offline machines', () => {
  const compose = read('./NewChat.jsx')
  // The machine is the one the + belongs to, or the one the page is on.
  assert.match(compose, /const missing = cloudMode && !item && \(needsMachine \|\| Boolean\(at\)\)/)
  assert.match(compose, /if \(missing \|\| \(at && item && !item\.online\) \|\| connection\.state !== 'connected'\)/)
  assert.match(compose, /picking && !missingMachine && !targetOffline && createPortal\(/)
})

test('ConsoleProvider forwards deviceId on removeProject and refreshModels', () => {
  const state = read('./state/console.jsx')
  assert.match(state, /async \(projectId, deviceId = null\) => \{\s*await api\.device\(deviceId\)\.removeProject\(projectId\)/)
  assert.match(state, /await api\.device\(deviceId\)\.catalogRefresh\(harnessId\)/)
})
