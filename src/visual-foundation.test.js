import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

const read = (file) => readFileSync(new URL(file, import.meta.url), 'utf8')
const [base, light] = read('./palette.css').split(':root[data-theme="light"]')

function luminance(token, palette) {
  const hex = palette.match(new RegExp(`--${token}: #([0-9a-f]{6});`, 'i'))?.[1]
  assert.ok(hex, `${token} must be an opaque surface or ink color`)
  const channels = hex.match(/../g).map((pair) => Number.parseInt(pair, 16) / 255)
  const [r, g, b] = channels.map((n) => n <= 0.04045 ? n / 12.92 : ((n + 0.055) / 1.055) ** 2.4)
  return 0.2126 * r + 0.7152 * g + 0.0722 * b
}

function contrast(foreground, background, palette) {
  const a = luminance(foreground, palette) + 0.05
  const b = luminance(background, palette) + 0.05
  return Math.max(a, b) / Math.min(a, b)
}

test('both entries load the visual foundation without relying on the sidebar', () => {
  for (const entry of ['./main.jsx', './web-main.jsx']) {
    assert.match(read(entry), /import '\.\/base\.css'/)
  }
  assert.doesNotMatch(read('./sidebar.css'), /@import ['"]\.\/base\.css['"]/)
})

test('the startup canvas matches before the app bundle is loaded', () => {
  const canvas = base.match(/--surface-canvas: (#[0-9a-f]{6});/i)?.[1]
  assert.ok(canvas)
  assert.ok(read('../public/ui-recovery.css').includes(`var(--surface-canvas, ${canvas})`))
  for (const file of ['tauri.conf.json', 'tauri.macos.conf.json']) {
    assert.equal(JSON.parse(read(`../src-tauri/${file}`)).app.windows[0].backgroundColor, canvas)
  }
})

for (const [mode, palette] of Object.entries({ dark: base, light })) {
  test('reading ink and focus hold up on every shared ' + mode + ' surface', () => {
    for (const surface of ['surface-canvas', 'surface-rail', 'surface-field', 'surface-raised', 'surface-composer', 'surface-menu']) {
      for (const ink of ['text-primary', 'text-secondary', 'text-muted', 'text-accent', 'attention', 'red', 'green']) {
        assert.ok(contrast(ink, surface, palette) >= 4.5, ink + ' on ' + surface)
      }
      assert.ok(contrast('focus-ring', surface, palette) >= 3, 'focus-ring on ' + surface)
    }
    assert.ok(contrast('on-attention-button', 'attention-button', palette) >= 4.5)
    assert.ok(contrast('surface-bubble', 'surface-canvas', palette) >= 1.1, 'the person’s own message shows on the page')
    for (const ink of ['text-primary', 'text-accent']) assert.ok(contrast(ink, 'surface-bubble', palette) >= 4.5, ink + ' in it')
  })
}

test('the main button of a page is the primary button, not a tint', () => {
  const devices = read('./devices.css')
  assert.match(devices, /\.dv-act\.primary \{[^}]*background: var\(--primary-button\);\s*color: var\(--on-primary-button\);/)
  assert.match(devices, /\.dv-act\.primary:hover:not\(:disabled\) \{[^}]*var\(--primary-button-hover\)/)
})
