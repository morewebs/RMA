import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'

const read = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')

test('Settings > Apps embeds the interactive AppsManager without the redundant static status table', () => {
  const settings = read('SettingsView.jsx')
  const sectionStart = settings.indexOf('id="stg-harnesses"')
  const sectionEnd = settings.indexOf('id="stg-agents"')
  assert.ok(sectionStart > 0 && sectionEnd > sectionStart, 'Settings Apps section exists')
  const appsSection = settings.slice(sectionStart, sectionEnd)

  assert.match(appsSection, /<AppsManager\b/)
  assert.match(appsSection, /\bembedded\b/)
  assert.doesNotMatch(appsSection, /harnessList\.map\(|!h\.available \? 'Missing'/)
})

test('HarnessManagerModal exports AppsManager with update checking, per-app update buttons, and search targets', () => {
  const manager = read('HarnessManagerModal.jsx')
  assert.match(manager, /export function AppsManager\(/)
  assert.match(manager, /updateHarness/)
  assert.match(manager, /checkAppUpdates/)
  assert.match(manager, /data-stg=\{app \? `harness-\$\{app\.id\}` : undefined\}/)
  assert.match(manager, /Check for updates/)
})

test('Settings > Apps shows tiles, or one dropdown when narrow, while the Apps window keeps its list', () => {
  const manager = read('HarnessManagerModal.jsx')
  const css = read('apps-manager.css')
  // Settings with room: every App as a tile. The dropdown goes only there.
  assert.match(read('SettingsView.jsx'), /tiles=\{!compact\}/)
  assert.match(manager, /tiles \? \(\s*<>\s*<AppTiles/)
  assert.match(css, /\.dv-apps--tiled \.dv-apps-app-picker\s*{\s*display:\s*none/)
  // Narrow Settings and phone screens: the dropdown in the details header.
  assert.match(manager, /data-picker="app"/)
  assert.match(manager, /selectedId=\{acpSelected \? '__acp__' : app\.id\}/)
  assert.doesNotMatch(css, /^\.dv-apps-app-picker\s*{\s*display:\s*none/m)
  // The Apps window: Apps listed beside the details, the dropdown only when narrow.
  assert.match(manager, /const listLayout = !embedded && !screen/)
  assert.match(manager, /listLayout \? \(\s*<div className="dv-apps-layout">\s*<nav className="dv-apps-nav"/)
  assert.match(css, /\.dv-apps-layout \.dv-apps-app-picker\s*{\s*display:\s*none/)
})

test('NewChat shows an update notice strictly for the currently selected app', () => {
  const view = read('NewChat.jsx')
  assert.match(view, /selectedAppUpdate\(currentHarness,\s*dismissedUpdates,\s*target \?\? 'here'\)/)
  assert.match(view, /className="nc-update-slot"/)
  assert.match(view, /updateHarness\(machineId,\s*appUpdate\.id,\s*\{ deviceId: target \}\)/)
})

test('MobileMachineScope forwards app update actions to the remote target machine', () => {
  const scope = read('MobileMachineScope.jsx')
  assert.match(scope, /const updateHarness = useCallback\(/)
  assert.match(scope, /const checkAppUpdates = useCallback\(/)
})
