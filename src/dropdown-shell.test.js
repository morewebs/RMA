// Every dropdown is one object: the pickers, the right-click and + menus,
// the composer's / menu and the effort panel share a shell (base.css
// --menu-* tokens), a row size and a motion. These tests keep the variant
// sheets from growing their own surfaces again.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

const read = (name) => readFileSync(new URL(name, import.meta.url), 'utf8')
const base = read('./base.css')
const palettes = read('./palette.css').split(':root[data-theme="light"]')

function luminance(token, palette) {
  const hex = palette.match(new RegExp(`--${token}: #([0-9a-f]{6});`, 'i'))?.[1]
  assert.ok(hex, `${token} must be an opaque colour`)
  const [r, g, b] = hex.match(/../g)
    .map((pair) => Number.parseInt(pair, 16) / 255)
    .map((n) => (n <= 0.04045 ? n / 12.92 : ((n + 0.055) / 1.055) ** 2.4))
  return 0.2126 * r + 0.7152 * g + 0.0722 * b
}

const block = (css, selector) => {
  const at = css.indexOf(`${selector} {`)
  assert.ok(at >= 0, selector)
  return css.slice(at, css.indexOf('}', at))
}

test('a menu is never darker than the composer it opens over', () => {
  for (const palette of palettes) assert.ok(luminance('surface-menu', palette) >= luminance('surface-composer', palette))
})

test('the pickers, the / menu and the effort panel wear the one shell', () => {
  for (const [file, selector] of [
    ['./pickermenu.css', '.nc-menu'],
    ['./composer-menus.css', '.cm-menu'],
    ['./effort-panel.css', '.effort-panel'],
  ]) {
    const rule = block(read(file), selector)
    for (const token of ['var(--surface-menu)', 'var(--menu-edge)', 'var(--menu-shadow)']) {
      assert.ok(rule.includes(token), `${file} ${selector} uses ${token}`)
    }
  }
})

test('the variant sheets say what differs, not a second look', () => {
  for (const file of ['./contextmenu.css', './project-picker.css', './workspace-layouts.css']) {
    const css = read(file)
    assert.doesNotMatch(css, /\.(nc|ctx)-menu[^{]*\{[^}]*background:/, `${file} repaints the panel`)
    assert.doesNotMatch(css, /\.(nc|ctx)-menu[^{]*\{[^}]*border-radius:/, `${file} reshapes the panel`)
  }
  // The cursor row is a fill, not an accent outline that jumps between rows.
  assert.doesNotMatch(read('./project-picker.css'), /border-color: var\(--accent\)/)
})

test('the new devices list is a menu too, with no shell of its own', () => {
  assert.match(read('./DeviceReview.jsx'), /className=\{`nc-menu nc-menu--wide cn-review/)
  assert.match(read('./DeviceReview.jsx'), /usePhoneSheet\(panelRef, onClose, phone\)/)
  const own = block(read('./notices.css'), '.cn-review')
  assert.doesNotMatch(own, /background|border|box-shadow/)
})

test('rows are 28px on desktop and their corners nest inside the panel', () => {
  assert.match(block(read('./pickermenu.css'), '.nc-item'), /min-block-size: var\(--control-compact\)/)
  assert.match(base, /--control-compact: 28px;/)
  const px = (token) => Number(base.match(new RegExp(`--${token}: (\\d+)px;`))?.[1])
  assert.equal(px('menu-row-radius') + px('menu-pad'), px('menu-radius'))
})

test('a menu arrives without a fade and leaves on the timer its owner waits for', () => {
  const unroll = base.match(/@keyframes menu-unroll \{[\s\S]*?\n\}/)?.[0]
  assert.ok(unroll)
  assert.doesNotMatch(unroll, /opacity/)
  const out = base.match(/--motion-menu-out: (\d+)ms;/)?.[1]
  assert.ok(out)
  assert.match(read('./use-picker-dismissal.js'), new RegExp(`const EXIT_MS = ${out}\\b`))
})

test('the pointer takes the cursor by moving, so arrow keys can scroll under it', () => {
  const picker = read('./PickerMenu.jsx')
  assert.match(picker, /onMouseMove=\{\(\) => \{\s*if \(i !== cursor\) setCursor\(i\)/)
  assert.doesNotMatch(picker, /onMouseEnter=\{\(\) => setCursor\(i\)\}/)
})
