import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'

const OWNED_FILES = [
  'teleport-ui.js',
  'TeleportOptionCard.jsx',
  'feed.js',
  'FeedView.jsx',
  'teleport-feed.css',
  'teleport-feed.test.js',
  'teleport-feed-wiring.test.js',
]

const OWNED_JSX = ['TeleportOptionCard.jsx', 'FeedView.jsx']

const read = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')

test('zero em/en dashes and zero internal plan or wave ids across all 7 owned files', () => {
  for (const file of OWNED_FILES) {
    const src = read(file)
    assert.doesNotMatch(src, /[\u2013\u2014]/, `${file} must not contain em or en dashes`)
    assert.doesNotMatch(
      src,
      /\b(W[12]-\d+|Wave\s*\d|Gap\s*\d)\b/i,
      `${file} must not contain internal wave or gap labels`,
    )
  }
})

test('user-facing JSX copy says App (never harness) and uses PickerMenu instead of native select', () => {
  for (const file of OWNED_JSX) {
    const src = read(file)
    assert.doesNotMatch(src, /<select\b/, `${file} must not draw a native <select>`)
    const jsxStart = src.indexOf('return (')
    assert.ok(jsxStart >= 0, `${file} renders JSX`)
    const jsxBody = src.slice(jsxStart)
    for (const match of jsxBody.matchAll(/(?<!=)>([^<>{]+)</g)) {
      const text = match[1].trim()
      if (!text) continue
      assert.doesNotMatch(
        text,
        /\bharness(es)?\b/i,
        `${file} user-facing copy must say App, found: "${text}"`,
      )
    }
  }
})

test('TeleportOptionCard and FeedView honor Toggle, PickerMenu, errorCopy, safeExternalUrl, and StrictMode refs', () => {
  const teleportCard = read('TeleportOptionCard.jsx')
  assert.match(teleportCard, /import Toggle from '\.\/Toggle\.jsx'/)
  assert.match(teleportCard, /import \{ errorCopy \} from '\.\/error-copy\.js'/)
  assert.match(teleportCard, /label="Move the chat with its changes"/)
  assert.match(teleportCard, /Moves local changes and live App state to the target machine/)
  assert.match(teleportCard, /This copy then freezes/)
  assert.match(teleportCard, /export function RemoteChildBadge/)
  assert.match(teleportCard, /Noise key changed/)
  assert.match(teleportCard, /branchOptRef\.current =/)

  const feedView = read('FeedView.jsx')
  assert.match(feedView, /import PickerMenu from '\.\/PickerMenu\.jsx'/)
  assert.match(feedView, /aria-haspopup="listbox"/)
  assert.match(feedView, /import \{ errorCopy \} from '\.\/error-copy\.js'/)
  assert.match(feedView, /safeExternalUrl\(item\.prUrl\)/)
  assert.match(feedView, /prefsRef\.current = next/)
})

test('teleport-feed.css uses dark tokens, zero drop shadows, and dual reduced-motion guards', () => {
  const css = read('teleport-feed.css')
  assert.match(css, /var\(--bg-app\)/)
  assert.match(css, /var\(--bg-side\)/)
  assert.match(css, /var\(--accent\)/)
  assert.match(css, /var\(--green\)/)
  assert.match(css, /var\(--red\)/)
  assert.doesNotMatch(css, /box-shadow/)
  assert.match(css, /@media \(prefers-reduced-motion: no-preference\)/)
  assert.match(css, /@media \(prefers-reduced-motion: reduce\)/)
  assert.match(css, /html\[data-reduce-motion\]/)
})

test('the activity pills keep one-line labels and scroll sideways when the page is too narrow', () => {
  const css = read('teleport-feed.css').replace(/\r\n/g, '\n')
  const block = (selector) => css.slice(css.indexOf(`\n${selector} {`), css.indexOf('}', css.indexOf(`\n${selector} {`)))
  assert.match(block('.tf-pill'), /white-space: nowrap;/)
  assert.match(block('.tf-pill'), /flex: none;/)
  assert.match(block('.tf-pills'), /max-width: 100%;/)
  assert.match(block('.tf-pills'), /overflow-x: auto;/)
})
