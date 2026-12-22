// The language layer. English is written where it is shown, t('English text'),
// and is its own key: a catalog (catalogs/<code>.json) maps it to another
// language, and whatever a catalog lacks shows in English. docs/i18n.md is the
// contract for new copy.
//
// Lookup, interpolation, plural fallback and the short date names are adapted
// from Coucou's i18n.ts (MIT, see THIRD-PARTY_NOTICES.md).

import { LANGUAGES, SHIPPED, isLanguage, resolveLanguage, systemLanguages } from './languages.js'

export * from './languages.js'

const PREFS_STORAGE_KEY = 'openremote-prefs'
const ISOLATE_START = '\u2068'
const ISOLATE_END = '\u2069'

let current = 'en'
let strings = {}
let loaders = {}
let failure = null
let requests = 0
let page = null
const listeners = new Set()

export const language = () => current
export const isRtl = (code = current) => LANGUAGES.some((l) => l.code === code && l.rtl)
export const direction = () => (isRtl() ? 'rtl' : 'ltr')
// The locale for Intl. Undefined in English, which keeps the system's own
// date and number formats.
export const locale = () => (current === 'en' ? undefined : current)

// Called after every language change; returns the unsubscribe.
export function onLanguageChange(listener) {
  listeners.add(listener)
  return () => listeners.delete(listener)
}

// Where catalogs come from: an import.meta.glob map, path to loader.
export function setCatalogs(modules) {
  loaders = modules
}

// Why the last switch did not happen, as { code, reason }, or null.
export const languageError = () => failure

async function loadCatalog(code) {
  const load = loaders[`./catalogs/${code}.json`]
  if (!load) throw new Error(`no catalog for ${code}`)
  const module = await load()
  const catalog = module?.default ?? module
  if (!catalog?.strings || typeof catalog.strings !== 'object') throw new Error(`the ${code} catalog has no strings`)
  return catalog.strings
}

// Switches language. The one on screen stays until the next one has loaded.
// Resolves true when the language changed.
export async function setLanguage(code) {
  if (!isLanguage(code)) return false
  // Every request supersedes a load still on its way, including a request for
  // the language already showing.
  const ticket = ++requests
  failure = null
  if (code === current) return false
  let next = {}
  if (code !== 'en') {
    try {
      next = await loadCatalog(code)
    } catch (error) {
      if (ticket === requests) failure = { code, reason: String(error?.message ?? error) }
      return false
    }
    if (ticket !== requests) return false
  }
  current = code
  strings = next
  if (page) applyDocumentLanguage(page.doc, page)
  for (const listener of [...listeners]) listener(code)
  return true
}

// <html lang> follows the language, so the webview picks fitting fonts, and
// data-dir says which way it reads. `whole` also turns the page itself around:
// the main window and chat windows do, overlay windows keep their geometry.
export function applyDocumentLanguage(doc, { whole = true } = {}) {
  const root = doc?.documentElement
  if (!root) return
  root.setAttribute('lang', current)
  root.setAttribute('data-dir', direction())
  if (whole) root.setAttribute('dir', direction())
  else root.removeAttribute('dir')
}

const lookup = (key) => (Object.hasOwn(strings, key) ? strings[key] : undefined)

function pickPlural(forms, count) {
  let category
  try {
    category = new Intl.PluralRules(current).select(count)
  } catch {
    category = count === 1 ? 'one' : 'other'
  }
  return forms[category] ?? forms.other ?? Object.values(forms)[0]
}

function fill(text, vars) {
  if (!vars) return text
  const isolate = isRtl()
  return text.replace(/\{(\w+)\}/g, (placeholder, name) => {
    if (!Object.hasOwn(vars, name)) return placeholder
    // Keeps a file name or a title in its own order inside a right-to-left
    // sentence.
    return isolate ? `${ISOLATE_START}${vars[name]}${ISOLATE_END}` : String(vars[name])
  })
}

// `key`, the English text, in the current language with its {placeholders}
// filled from `vars`.
export function t(key, vars) {
  const found = lookup(key)
  if (typeof found === 'string') return fill(found, vars)
  return fill((found && pickPlural(found, Number(vars?.count ?? 0))) ?? key, vars)
}

// A count and its words: tn('{count} file', '{count} files', n). The catalog
// entry is keyed by the English plural and holds the forms the language needs.
export function tn(one, other, count, vars) {
  const found = lookup(other)
  const text = typeof found === 'string' ? found : found && pickPlural(found, count)
  return fill(text ?? (count === 1 ? one : other), { ...vars, count })
}

// Marks a literal as a key without translating it, for tables built when a
// module loads. Translate with t() where it is shown.
export const N_ = (key) => key

// A table of labels read in the current language on every access.
export function labels(keys) {
  const out = {}
  for (const name of Object.keys(keys)) {
    Object.defineProperty(out, name, { enumerable: true, get: () => t(keys[name]) })
  }
  return out
}

// Settles the language before the first paint. The pick comes from
// `readPrefs().language`; with `win`, later changes to it (made in another
// window) and to the system's languages are followed. A catalog slower than
// `timeoutMs` does not hold the paint: it applies when it arrives.
// `dev` allows ?i18n=<code> to force any language, shipped or not.
export async function bootLanguage({
  doc = globalThis.document,
  nav = globalThis.navigator,
  win,
  readPrefs = () => ({}),
  windowKind = null,
  search = '',
  dev = false,
  shipped = SHIPPED,
  timeoutMs = 1500,
} = {}) {
  page = { doc, whole: !windowKind }
  applyDocumentLanguage(doc, page)
  const forced = dev ? new URLSearchParams(search).get('i18n') : null
  // A forced language is for looking at a layout, so it needs no words yet.
  const catalog = `./catalogs/${forced}.json`
  if (isLanguage(forced) && forced !== 'en' && !loaders[catalog]) {
    loaders = { ...loaders, [catalog]: async () => ({ strings: {} }) }
  }
  const resolve = () => resolveLanguage(readPrefs()?.language, systemLanguages(nav), shipped)
  if (win && !isLanguage(forced)) {
    win.addEventListener('storage', (event) => {
      // A null key is a cleared store.
      if (event.key === null || event.key === PREFS_STORAGE_KEY) setLanguage(resolve())
    })
    win.addEventListener('languagechange', () => setLanguage(resolve()))
  }
  let timer
  await Promise.race([
    setLanguage(isLanguage(forced) ? forced : resolve()),
    new Promise((done) => {
      timer = setTimeout(done, timeoutMs)
    }),
  ])
  clearTimeout(timer)
}

// The person's choice from a picker: '' for System, else a code. Saved first,
// so the screen never shows a language that a restart would forget.
export async function chooseLanguage(picked, { save, system = systemLanguages(), shipped = SHIPPED }) {
  if (!save({ language: picked })) return { saved: false, switched: false }
  return { saved: true, switched: await setLanguage(resolveLanguage(picked, system, shipped)) }
}

// ── Formatting ──────────────────────────────────────────────────────────────

const formatters = new Map()

function formatWith(Formatter, options, run) {
  try {
    const key = `${Formatter.name}|${locale()}|${JSON.stringify(options)}`
    let formatter = formatters.get(key)
    if (!formatter) {
      formatter = new Formatter(locale(), options)
      formatters.set(key, formatter)
    }
    return run(formatter)
  } catch {
    try {
      return run(new Formatter('en', options))
    } catch {
      return ''
    }
  }
}

export const formatDate = (value, options = {}) =>
  formatWith(Intl.DateTimeFormat, options, (f) => f.format(value instanceof Date ? value : new Date(value)))
export const formatNumber = (value, options = {}) => formatWith(Intl.NumberFormat, options, (f) => f.format(value))
export const formatList = (items, options = {}) => formatWith(Intl.ListFormat, options, (f) => f.format(items))

// Fixed English abbreviations; other languages ask Intl.
const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec']
const WEEKDAYS = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat']
// Months count from 0, days of the week from Sunday; 7 January 2024 was one.
const utc = (month, day, options) => formatDate(Date.UTC(2024, month, day), { ...options, timeZone: 'UTC' })

export const monthShort = (month) => (current === 'en' ? MONTHS[month] ?? '' : utc(month, 15, { month: 'short' }))
export const weekdayShort = (day) => (current === 'en' ? WEEKDAYS[day] ?? '' : utc(0, 7 + day, { weekday: 'short' }))
export const dayMonth = (month, day) =>
  current === 'en' ? `${MONTHS[month] ?? ''} ${day}` : utc(month, day, { month: 'short', day: 'numeric' })

// Fallback families for the scripts Inter does not cover, for text drawn on a
// canvas: append it to the font-family list.
export const SCRIPT_FONTS = [
  'Microsoft YaHei UI', 'PingFang SC', 'Microsoft JhengHei UI', 'PingFang TC', 'Nirmala UI',
  'Kohinoor Devanagari', 'Kohinoor Bangla', 'Segoe UI', 'Geeza Pro', 'Leelawadee UI', 'Thonburi',
  'Malgun Gothic', 'Apple SD Gothic Neo', 'Yu Gothic UI', 'Hiragino Sans', 'Noto Sans Devanagari',
  'Noto Sans Bengali', 'Noto Sans Arabic', 'Noto Sans Thai', 'Noto Sans CJK SC',
].map((family) => `'${family}'`).join(', ')
