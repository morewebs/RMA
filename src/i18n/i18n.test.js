import assert from 'node:assert/strict'
import { existsSync, readFileSync, readdirSync } from 'node:fs'
import test from 'node:test'

import {
  N_, SCRIPT_FONTS, applyDocumentLanguage, bootLanguage, chooseLanguage, dayMonth, direction, formatDate,
  formatList, formatNumber, isRtl, isShipped, labels, language, languageError, locale, monthShort,
  onLanguageChange, resolveLanguage, setCatalogs, setLanguage, systemLanguages, t, tn, weekdayShort,
} from './index.js'
import { LANGUAGES, LANGUAGE_CODES, SHIPPED, isLanguage, matchTag } from './languages.js'
import { languageOptions } from './options.js'
import { phoneLanguage, shellLanguage } from './native.js'

const json = (name) => JSON.parse(readFileSync(new URL(name, import.meta.url), 'utf8'))
const fixture = (code) => async () => ({ default: json(`./fixtures/${code}.json`) })
const CATALOGS = Object.fromEntries(['fr', 'ar', 'ru'].map((code) => [`./catalogs/${code}.json`, fixture(code)]))

async function inLanguage(code, run) {
  setCatalogs(CATALOGS)
  await setLanguage(code)
  try {
    await run()
  } finally {
    await setLanguage('en')
  }
}

const stubDoc = () => ({
  documentElement: {
    attributes: {},
    setAttribute(name, value) { this.attributes[name] = value },
    removeAttribute(name) { delete this.attributes[name] },
  },
})

const stubWindow = () => {
  const handlers = {}
  return {
    addEventListener: (type, fn) => { handlers[type] = fn },
    removeEventListener: (type) => { delete handlers[type] },
    fire: (type, event = {}) => handlers[type]?.(event),
    handlers,
  }
}

const settle = () => new Promise((resolve) => setImmediate(resolve))

test('the language list is English and sixteen more, each in its own name', () => {
  assert.deepEqual(LANGUAGE_CODES, ['en', 'zh-Hans', 'zh-Hant', 'hi', 'es', 'ar', 'fr', 'bn', 'pt-BR', 'ru', 'id', 'de', 'tr', 'th', 'ko', 'ja', 'it'])
  assert.equal(LANGUAGES.find((l) => l.code === 'ja').name, '日本語')
  assert.deepEqual(LANGUAGES.filter((l) => l.rtl).map((l) => l.code), ['ar'])
  assert.equal(isLanguage('it'), true)
  assert.equal(isLanguage('constructor'), false)
})

test('only English and languages with a catalog are shipped', () => {
  assert.equal(SHIPPED[0], 'en')
  assert.equal(isShipped('en'), true)
  for (const code of SHIPPED) {
    assert.ok(isLanguage(code), code)
    if (code !== 'en') assert.ok(existsSync(new URL(`./catalogs/${code}.json`, import.meta.url)), `${code} is offered without a catalog`)
  }
})

test('every catalog on disk is for a known language and has the catalog shape', () => {
  const dir = new URL('./catalogs/', import.meta.url)
  const files = existsSync(dir) ? readdirSync(dir).filter((name) => name.endsWith('.json')) : []
  for (const file of files) {
    const catalog = json(`./catalogs/${file}`)
    assert.equal(`${catalog.language}.json`, file)
    assert.ok(isLanguage(catalog.language) && catalog.language !== 'en', file)
    assert.equal(typeof catalog.strings, 'object', file)
    assert.ok(Array.isArray(catalog.reviewed), file)
  }
})

test('the system languages resolve to the first one RMA knows', () => {
  for (const { picked = '', system, expect } of json('./fixtures/resolve-cases.json')) {
    assert.equal(resolveLanguage(picked, system), expect, `${picked} ${system.join(',')}`)
  }
  assert.equal(matchTag('nl-NL'), null)
  assert.equal(matchTag(undefined), null)
})

test('resolution can be limited to the languages that ship', () => {
  assert.equal(resolveLanguage('', ['fr-FR', 'de-DE'], ['en', 'de']), 'de')
  assert.equal(resolveLanguage('fr', ['de-DE'], ['en', 'de']), 'de')
  assert.equal(resolveLanguage('fr', ['nl'], ['en']), 'en')
})

test('system languages keep their order and include navigator.language', () => {
  assert.deepEqual(systemLanguages({ languages: ['fr-FR', 'en'], language: 'de' }), ['fr-FR', 'en', 'de'])
  assert.deepEqual(systemLanguages({ language: 'de' }), ['de'])
  assert.deepEqual(systemLanguages(null), [])
})

test('English is the key itself, with placeholders filled', () => {
  assert.equal(t('Allow'), 'Allow')
  assert.equal(t('Hello {name}', { name: 'Ada' }), 'Hello Ada')
  assert.equal(t('Hello {name}'), 'Hello {name}')
  assert.equal(t('Hello {name} {toString}', { name: 0 }), 'Hello 0 {toString}')
  assert.equal(tn('{count} chat', '{count} chats', 1), '1 chat')
  assert.equal(tn('{count} chat', '{count} chats', 0), '0 chats')
  assert.equal(tn('{count} chat', '{count} chats', 2), '2 chats')
})

test('a catalog answers, and what it lacks falls back to English', async () => {
  await inLanguage('fr', () => {
    assert.equal(t('Allow'), 'Autoriser')
    assert.equal(t('Deny'), 'Deny')
    assert.equal(t('constructor'), 'constructor')
    assert.equal(t('Deny {name}', { name: 'x' }), 'Deny x')
    assert.equal(tn('{count} chat', '{count} chats', 0), '0 discussion')
    assert.equal(tn('{count} chat', '{count} chats', 1), '1 discussion')
    assert.equal(tn('{count} chat', '{count} chats', 5), '5 discussions')
    assert.equal(t('{count} chats', { count: 5 }), '5 discussions')
    assert.equal(tn('{count} file left', '{count} files left', 1), '1 restants')
    assert.equal(tn('{count} day', '{count} days', 1), '1 day')
    assert.equal(tn('{count} day', '{count} days', 3), '3 days')
  })
})

test('plural forms follow Intl.PluralRules', async () => {
  const chats = (n) => tn('{count} chat', '{count} chats', n)
  await inLanguage('ru', () => {
    assert.deepEqual([1, 3, 5, 21].map(chats), ['1 чат', '3 чата', '5 чатов', '21 чат'])
  })
  await inLanguage('ar', () => {
    assert.deepEqual([0, 1, 2, 3, 11, 100].map((n) => chats(n).replace(/[\u2068\u2069]/g, '')), ['z 0', 'o', 'w', 'f 3', 'm 11', 'x 100'])
  })
})

test('interpolated values are isolated only when reading right to left', async () => {
  await inLanguage('ar', () => {
    assert.equal(t('Hello {name}', { name: 'a.txt' }), 'مرحبا \u2068a.txt\u2069')
    assert.equal(isRtl(), true)
    assert.equal(direction(), 'rtl')
  })
  await inLanguage('fr', () => assert.equal(t('Hello {name}', { name: 'a.txt' }), 'Bonjour a.txt'))
  assert.equal(direction(), 'ltr')
})

test('N_ marks a key and labels() reads in the current language', async () => {
  assert.equal(N_('Allow'), 'Allow')
  const table = labels({ allow: N_('Allow'), deny: N_('Deny') })
  assert.deepEqual(Object.keys(table), ['allow', 'deny'])
  assert.equal(table.allow, 'Allow')
  await inLanguage('fr', () => assert.equal(table.allow, 'Autoriser'))
})

test('a switch tells each listener once, and the same language tells nobody', async () => {
  setCatalogs(CATALOGS)
  const heard = []
  const stop = onLanguageChange((code) => heard.push(code))
  assert.equal(await setLanguage('en'), false)
  assert.equal(await setLanguage('xx'), false)
  assert.equal(await setLanguage('fr'), true)
  assert.equal(await setLanguage('fr'), false)
  assert.equal(await setLanguage('en'), true)
  stop()
  await setLanguage('fr')
  await setLanguage('en')
  assert.deepEqual(heard, ['fr', 'en'])
})

test('a catalog that fails to load keeps the language and says why', async () => {
  setCatalogs({ './catalogs/de.json': async () => { throw new Error('offline') } })
  assert.equal(await setLanguage('de'), false)
  assert.equal(language(), 'en')
  assert.deepEqual(languageError(), { code: 'de', reason: 'offline' })
  assert.equal(await setLanguage('ko'), false)
  assert.equal(languageError().code, 'ko')
  setCatalogs(CATALOGS)
  assert.equal(await setLanguage('fr'), true)
  assert.equal(languageError(), null)
  await setLanguage('en')
})

test('the latest choice wins over a slower load', async () => {
  let release
  setCatalogs({ ...CATALOGS, './catalogs/fr.json': () => new Promise((resolve) => { release = () => resolve(json('./fixtures/fr.json')) }) })
  const slow = setLanguage('fr')
  assert.equal(await setLanguage('en'), false)
  release()
  assert.equal(await slow, false)
  assert.equal(language(), 'en')
})

test('the document carries the language, and only whole windows turn around', () => {
  const page = stubDoc()
  applyDocumentLanguage(page)
  assert.deepEqual(page.documentElement.attributes, { lang: 'en', 'data-dir': 'ltr', dir: 'ltr' })
  const overlay = stubDoc()
  applyDocumentLanguage(overlay, { whole: false })
  assert.deepEqual(overlay.documentElement.attributes, { lang: 'en', 'data-dir': 'ltr' })
})

test('boot resolves the preference, applies it, and follows later changes', async () => {
  setCatalogs(CATALOGS)
  const doc = stubDoc()
  const win = stubWindow()
  const nav = { languages: ['fr-FR'] }
  let prefs = { language: '' }
  await bootLanguage({ doc, win, nav, readPrefs: () => prefs, shipped: ['en', 'fr', 'ar'] })
  assert.equal(language(), 'fr')
  assert.equal(doc.documentElement.attributes.lang, 'fr')

  prefs = { language: 'ar' }
  win.fire('storage', { key: 'unrelated' })
  await settle()
  assert.equal(language(), 'fr')
  win.fire('storage', { key: 'openremote-prefs' })
  await settle()
  assert.equal(language(), 'ar')
  assert.equal(doc.documentElement.attributes.dir, 'rtl')

  prefs = { language: '' }
  nav.languages = ['en-GB']
  win.fire('languagechange')
  await settle()
  assert.equal(language(), 'en')
  assert.equal(doc.documentElement.attributes.dir, 'ltr')
})

test('an overlay boots without turning its page around', async () => {
  setCatalogs(CATALOGS)
  const doc = stubDoc()
  await bootLanguage({ doc, nav: { languages: ['ar'] }, shipped: ['en', 'ar'], windowKind: 'island' })
  assert.equal(doc.documentElement.attributes['data-dir'], 'rtl')
  assert.equal(doc.documentElement.attributes.dir, undefined)
  await setLanguage('en')
  await bootLanguage({ doc: stubDoc() })
})

test('a language that does not ship is not booted into, except in development', async () => {
  setCatalogs(CATALOGS)
  await bootLanguage({ doc: stubDoc(), nav: { languages: ['fr-FR'] }, search: '?i18n=ru', shipped: ['en'] })
  assert.equal(language(), 'en')
  await bootLanguage({ doc: stubDoc(), search: '?i18n=ru', shipped: ['en'], dev: true })
  assert.equal(language(), 'ru')
  await setLanguage('en')
})

test('a development build forces a language that has no catalog yet', async () => {
  setCatalogs(CATALOGS)
  const doc = stubDoc()
  await bootLanguage({ doc, search: '?i18n=ja', shipped: ['en'], dev: true })
  assert.equal(language(), 'ja')
  assert.equal(direction(), 'ltr')
  assert.equal(t('Allow'), 'Allow')
  await setLanguage('en')
  setCatalogs(CATALOGS)
})

test('a slow catalog never holds the first paint', async () => {
  let release
  setCatalogs({ './catalogs/fr.json': () => new Promise((resolve) => { release = () => resolve(json('./fixtures/fr.json')) }) })
  await bootLanguage({ doc: stubDoc(), nav: { languages: ['fr'] }, shipped: ['en', 'fr'], timeoutMs: 5 })
  assert.equal(language(), 'en')
  release()
  await settle()
  assert.equal(language(), 'fr')
  await setLanguage('en')
})

test('a choice is saved first, and one that cannot be saved changes nothing', async () => {
  setCatalogs(CATALOGS)
  const saved = []
  const options = { system: ['en-US'], shipped: ['en', 'fr'] }
  assert.deepEqual(await chooseLanguage('fr', { ...options, save: () => false }), { saved: false, switched: false })
  assert.equal(language(), 'en')
  const save = (prefs) => saved.push(prefs) > 0
  assert.deepEqual(await chooseLanguage('fr', { ...options, save }), { saved: true, switched: true })
  assert.deepEqual(await chooseLanguage('', { ...options, save }), { saved: true, switched: true })
  assert.deepEqual(saved, [{ language: 'fr' }, { language: '' }])
  assert.equal(language(), 'en')
})

test('the picker offers System first, then only what ships, in table order', () => {
  const only = languageOptions('', ['en'], 'en')
  assert.deepEqual(only.items.map((i) => i.id), ['', 'en'])
  const some = languageOptions('ar', ['en', 'fr', 'ar'], 'fr')
  assert.deepEqual(some.items, [
    { id: '', name: 'System', detail: 'Français' },
    { id: 'en', name: 'English', lang: 'en' },
    { id: 'ar', name: 'العربية', lang: 'ar' },
    { id: 'fr', name: 'Français', lang: 'fr' },
  ])
  assert.equal(some.selectedId, 'ar')
  assert.equal(languageOptions('ja', ['en'], 'en').selectedId, '')
})

test('English keeps the system locale and fixed short names', () => {
  assert.equal(locale(), undefined)
  assert.equal(monthShort(9), 'Oct')
  assert.equal(weekdayShort(1), 'Mon')
  assert.equal(dayMonth(8, 28), 'Sep 28')
  assert.equal(formatNumber(1217), new Intl.NumberFormat().format(1217))
  assert.equal(formatList(['a', 'b'], { type: 'conjunction' }), new Intl.ListFormat(undefined, { type: 'conjunction' }).format(['a', 'b']))
  assert.equal(formatDate(Number.NaN), '')
})

test('another language formats with its own locale', async () => {
  await inLanguage('fr', () => {
    assert.equal(locale(), 'fr')
    assert.match(monthShort(9), /^oct/)
    assert.equal(formatNumber(1.5), '1,5')
    assert.equal(formatList(['a', 'b']), 'a et b')
    assert.equal(formatDate(Date.UTC(2024, 0, 15), { month: 'long', timeZone: 'UTC' }), 'janvier')
  })
  assert.match(SCRIPT_FONTS, /'Microsoft YaHei UI'/)
})

test('the shell and phone halves report that they are not there', async () => {
  assert.equal(shellLanguage.available, false)
  assert.deepEqual(await shellLanguage.set('fr', ['fr']), { status: 'unavailable' })
  assert.equal(typeof (await shellLanguage.listen(() => {})), 'function')
  assert.equal(phoneLanguage.available, false)
  assert.deepEqual(await phoneLanguage.get(), { status: 'unavailable' })
  assert.deepEqual(await phoneLanguage.set('fr'), { status: 'unavailable' })
})
