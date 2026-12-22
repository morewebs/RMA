// How the language layer is attached to the console. Source text, because the
// console suite has no renderer.

import assert from 'node:assert/strict'
import { readFileSync, readdirSync } from 'node:fs'
import test from 'node:test'

import { loadPrefs, savePrefs } from '../settings.js'
import { readableSource } from './source-text.js'

const read = (file) => readFileSync(new URL(file, import.meta.url), 'utf8')

test('both entries settle the language before the first paint', () => {
  for (const entry of ['../main.jsx', '../web-main.jsx']) {
    const source = read(entry)
    assert.match(source, /import \{ bootLanguage \} from '\.\/i18n\/boot\.js'/, entry)
    assert.ok(source.indexOf('bootLanguage(') < source.indexOf('.render('), entry)
    assert.match(source, /<LanguageProvider>\s*\{\(\) =>/, entry)
  }
  assert.match(read('../main.jsx'), /bootLanguage\(\{ windowKind: overlay \}\)/)
})

test('catalogs are separate chunks and a switch never remounts or reloads', () => {
  assert.match(read('./boot.js'), /import\.meta\.glob\('\.\/catalogs\/\*\.json'\)/)
  const react = read('./react.jsx')
  assert.match(react, /useSyncExternalStore\(onLanguageChange, language\)/)
  for (const file of ['./index.js', './boot.js', './react.jsx']) {
    assert.doesNotMatch(read(file), /key=\{lang|location\.reload/, file)
  }
})

test('a file that imports t declares no other t', () => {
  const root = new URL('../', import.meta.url)
  for (const file of readdirSync(root, { recursive: true })) {
    if (!/\.jsx?$/.test(file) || /\.test\.js$/.test(file)) continue
    const source = readFileSync(new URL(file.replaceAll('\\', '/'), root), 'utf8')
    if (!/import \{[^}]*(?<![\w$])t(?![\w$])[^}]*\} from '[^']*i18n\/(index|boot)\.js'/.test(source)) continue
    assert.doesNotMatch(source, /\b(const|let|var|function) t\b|\(t\) =>|(?<![\w$.])t =>/, file)
  }
})

test('the language preference is kept only when it names a language', () => {
  const real = globalThis.localStorage
  const data = new Map()
  globalThis.localStorage = {
    getItem: (key) => data.get(key) ?? null,
    setItem: (key, value) => data.set(key, String(value)),
  }
  try {
    assert.equal(loadPrefs().language, '')
    assert.equal(savePrefs({ density: 'compact' }), true)
    assert.equal(savePrefs({ language: 'fr' }), true)
    assert.equal(loadPrefs().language, 'fr')
    assert.equal(loadPrefs().density, 'compact')
    savePrefs({ language: 'tlh' })
    assert.equal(loadPrefs().language, '')
  } finally {
    globalThis.localStorage = real
  }
})

test('guard tests can read wrapped copy as it was written', () => {
  const cases = [
    ["<h2 id=\"x\">{t('Apps')}</h2>", '<h2 id="x">Apps</h2>'],
    ["<input placeholder={t('Search')} />", '<input placeholder="Search" />'],
    ["<p>{t(\"It's here\")}</p>", "<p>It's here</p>"],
    ["<p>{t('It\\'s here')}</p>", "<p>It's here</p>"],
    ['<p>{t(`Ready`)}</p>', '<p>Ready</p>'],
    ["<p>{t('Hi {name}', { name })}</p>", '<p>Hi {name}</p>'],
    ["row({ label: t('Allow'), id: N_('Deny') })", "row({ label: 'Allow', id: 'Deny' })"],
    ["format('x'); it('y'); a.t('z')", "format('x'); it('y'); a.t('z')"],
    ['t(`Ran ${n}`)', 't(`Ran ${n}`)'],
  ]
  for (const [wrapped, plain] of cases) assert.equal(readableSource(wrapped), plain, wrapped)
})
