import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

const read = (name) => readFileSync(new URL(name, import.meta.url), 'utf8')

test('shared entrance motion has a visible starting contrast and settles within 200 ms', () => {
  const css = read('./base.css')
  assert.match(css, /@keyframes ui-settle\s*\{\s*from\s*\{\s*opacity:\s*var\(--motion-from, 0\.35\);\s*\}\s*\}/)
  for (const [name, duration] of [['menu', 160], ['view', 180], ['dialog', 200]]) {
    assert.match(css, new RegExp(`--motion-${name}: ${duration}ms;`))
  }
})

test('menus, dialogs and sidebar feedback opt into motion only if both settings allow it', () => {
  for (const [file, selectors] of [
    ['pickermenu.css', ['.nc-menu:not(.is-out)']],
    ['devices.css', ['.dv-modal-backdrop']],
    ['view-popup.css', ['.vp-backdrop::before', '.vp-window']],
    ['settings.css', ['.stg-section:not([hidden]) .stg-title']],
    ['workspace-pane.css', ['.workspace-pane-view']],
    ['sidebar.css', ['.sb-mode-fade', '.chat-undo', '.project-caret', '.project-chat-list[data-project-reveal]', '.sb-foot-shortcut:active .sb-foot-icon > svg']],
  ]) {
    const css = read(file)
    const gate = css.indexOf('@media (prefers-reduced-motion: no-preference)')
    assert.ok(gate >= 0, file)
    for (const selector of selectors) {
      assert.ok(css.slice(gate).includes(`html:not([data-reduce-motion]) ${selector}`), `${file}: ${selector}`)
    }
  }
})

test('closing a Settings picker does not delay the next interaction', () => {
  const pages = ['Startup', 'Browser'].map((name) => read(`./settings-pages/${name}.jsx`))
  for (const page of pages) assert.match(page, /useAnchoredPicker\('settings'\)/)
  assert.match(read('./use-anchored-picker.js'), /const close = useCallback\(\(\) => setRequest\(null\), \[\]\)/)
  for (const page of pages) assert.doesNotMatch(page, /pickerLeaving|leaving=\{/)
})

test('the compact Settings back shortcut defers to an open anchored picker', () => {
  const settings = read('./SettingsView.jsx')
  assert.match(settings, /const pageBusy = Object\.values\(reports\)\.some\(\(\{ busy \}\) => busy\)/)
  assert.match(settings, /if \(pageBusy\) return/)
  // Every page with a menu, a dialog of its own or a key capture says so.
  for (const [name, busy] of [
    ['Startup', /busy: menus\.anyOpen/],
    ['Browser', /busy: menus\.anyOpen/],
    ['Keyboard', /busy: Boolean\(capturing\)/],
    ['Archived', /busy: Boolean\(deletion\.modal\)/],
    ['About', /busy: about/],
  ]) assert.match(read(`./settings-pages/${name}.jsx`), busy, name)
})

test('opening a project reveals its chat list, not the layout or project header', () => {
  const css = read('./sidebar.css')
  const sidebar = read('./Sidebar.jsx')
  assert.match(css, /@keyframes sb-project-reveal\s*\{\s*from\s*\{\s*opacity: 0\.4;\s*translate: 0 -5px;/)
  assert.match(sidebar, /setRevealedProject\(collapsed\[id\] \? id : null\)/)
  assert.match(sidebar, /className="project-chat-list" data-project-reveal=\{!searching && revealedProject === project\.id \? '' : undefined\}/)
})
