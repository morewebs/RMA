// How the settings search matches: every word, whatever the case and accents,
// a tab before the rows inside it, then the row whose name says most of the
// words, at most thirty, and in the person's own language as well as English.

import assert from 'node:assert/strict'
import test from 'node:test'
import { setCatalogs, setLanguage } from './i18n/index.js'
import { RESULT_LIMIT, fold, searchSettings } from './settings-search.js'

const entry = (key, label, more = {}) => ({ key, section: 'startup', label, detail: '', terms: [], ...more })

test('case and accents do not matter, and part of a word is enough', () => {
  assert.equal(fold('Écran RÉGLAGE'), 'ecran reglage')
  assert.equal(searchSettings('ecran', [entry('a', 'Écran')]).length, 1)
  assert.equal(searchSettings('ÉCRAN', [entry('a', 'Ecran')]).length, 1)
  assert.equal(searchSettings('olum', [entry('a', 'Volume')]).length, 1)
})

test('every word must be on the same entry, and scattered letters do not count', () => {
  const rows = [entry('a', 'Keep running in the tray'), entry('b', 'Pause the tray'), entry('c', 'Pause')]
  assert.deepEqual(searchSettings('tray pause', rows).map((e) => e.key), ['b'])
  assert.deepEqual(searchSettings('krtt', rows), [])
})

test('a tab whose name holds every word comes before the rows inside it', () => {
  const rows = [
    entry('row', 'Window & startup position', { detail: '' }),
    entry('startup', 'Window & startup'),
  ]
  assert.deepEqual(searchSettings('window startup', rows).map((e) => e.key), ['startup', 'row'])
})

test('among rows, the name holding more of the words comes first', () => {
  const rows = [
    entry('one', 'Sound', { terms: ['volume'] }),
    entry('two', 'Sound volume'),
  ]
  assert.deepEqual(searchSettings('sound volume', rows).map((e) => e.key), ['two', 'one'])
})

test('at most thirty results', () => {
  const rows = Array.from({ length: 31 }, (_, i) => entry(`r${i}`, `Sound ${i}`))
  assert.equal(RESULT_LIMIT, 30)
  assert.equal(searchSettings('sound', rows).length, 30)
})

test('a translated name is found, and the English one still is', async () => {
  setCatalogs({ './catalogs/fr.json': async () => ({ strings: { 'Launch at login': 'Lancer à l’ouverture' } }) })
  assert.equal(await setLanguage('fr'), true)
  try {
    const rows = [entry('a', 'Launch at login')]
    assert.equal(searchSettings('ouverture', rows).length, 1)
    assert.equal(searchSettings('launch', rows).length, 1)
  } finally {
    await setLanguage('en')
  }
})
