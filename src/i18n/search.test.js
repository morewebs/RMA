import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

import { rankSearchRows, searchMessageRows, searchSettingRows } from '../app-search.js'
import { filterPickerItems, matchRange } from '../picker-filter.js'
import { searchSettings } from '../settings-search.js'
import { fuzzyScore } from '../shortcuts.js'
import { setCatalogs, setLanguage } from './index.js'
import { findFolded, normalizeSearch } from './search-text.js'

async function inFrench(run) {
  setCatalogs({
    './catalogs/fr.json': async () => ({
      default: { strings: { Appearance: 'Apparence', 'Compact density': 'Densité compacte', Preferences: 'Préférences' } },
    }),
  })
  await setLanguage('fr')
  try {
    await run()
  } finally {
    await setLanguage('en')
  }
}

test('search text ignores case and accents', () => {
  assert.equal(normalizeSearch('  Türkçe Ayarlar '), 'turkce ayarlar')
  assert.equal(normalizeSearch('İstanbul'), 'istanbul')
  assert.equal(normalizeSearch(null), '')
  assert.ok(fuzzyScore('densite', 'Densité compacte') > 800)
  assert.deepEqual(filterPickerItems([{ name: 'Español' }, { name: 'Deutsch' }], 'espanol'), [{ name: 'Español' }])
})

test('a match found in folded text is cut from the text as written', () => {
  const text = 'voilà un café ici'
  const hit = findFolded(text, 'cafe')
  assert.equal(text.slice(hit.start, hit.end), 'café')
  assert.equal(findFolded(text, 'the'), null)
  const rows = searchMessageRows('cafe', [{ id: 's' }], { s: { timeline: [{ kind: 'message', id: 'm', role: 'user', text }] } })
  assert.equal(rows.length, 1)
})

test('settings search reads the translated words and still knows the English ones', async () => {
  await inFrench(() => {
    assert.ok(searchSettings('apparence').some((e) => e.key === 'appearance'))
    assert.equal(searchSettings('densite')[0].key, 'appearance-density')
    assert.equal(searchSettings('density')[0].key, 'appearance-density')
  })
})

test('the language row is found by the word for language in other languages', () => {
  for (const word of ['language', 'язык', '语言', 'idioma', 'lingua', 'لغة']) {
    assert.equal(searchSettings(word)[0]?.key, 'appearance-language', word)
  }
})

test('app search reads translated names and places', async () => {
  await inFrench(() => {
    const rows = searchSettingRows()
    assert.equal(rankSearchRows('densite', rows)[0].key, 'setting:appearance-density')
    assert.ok(rankSearchRows('preferences', rows).some((r) => r.key === 'setting:appearance-density'))
    // What the person named is never read through the catalog.
    assert.deepEqual(rankSearchRows('apparence', [{ name: 'Appearance', veiled: true }]), [])
  })
})

test('a paired browser can find the language row', () => {
  assert.ok(searchSettingRows({ web: true, paired: true }).some((r) => r.key === 'setting:appearance-language'))
})

const read = (file) => readFileSync(new URL(file, import.meta.url), 'utf8')

test('the language row saves before switching and lists languages by their own names', () => {
  const row = read('../LanguageRow.jsx')
  assert.match(row, /data-stg="appearance-language"/)
  assert.match(row, /chooseLanguage\(/)
  assert.match(row, /<PickerMenu/)
  assert.doesNotMatch(row, /<select|box-shadow|\u2014/)
  assert.match(row, /<Translate /)
  assert.match(read('../PickerMenu.jsx'), /lang=\{item\.lang\}/)
  assert.match(read('../SettingsView.jsx'), /<LanguageRow \/>/)
  assert.match(read('../web/WebSettingsView.jsx'), /<LanguageRow \/>/)
})

test('a picker marks the accented letters it matched', () => {
  assert.deepEqual(matchRange('Español', ' espanol '), { start: 0, end: 7 })
  assert.equal(matchRange('Deutsch', ''), null)
  assert.match(read('../PickerMenu.jsx'), /matchRange\(name, query\)/)
})
