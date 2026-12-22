// The languages RMA can be shown in, and how a system language tag is matched
// to one of them. Plain data and pure functions, so the preference store can
// check a value without loading the translator.

import shipped from './shipped.json' with { type: 'json' }

// Picker order. Each name is the language's own.
export const LANGUAGES = Object.freeze([
  ['en', 'English'],
  ['zh-Hans', '简体中文'],
  ['zh-Hant', '繁體中文'],
  ['hi', 'हिन्दी'],
  ['es', 'Español'],
  ['ar', 'العربية', true],
  ['fr', 'Français'],
  ['bn', 'বাংলা'],
  ['pt-BR', 'Português (Brasil)'],
  ['ru', 'Русский'],
  ['id', 'Bahasa Indonesia'],
  ['de', 'Deutsch'],
  ['tr', 'Türkçe'],
  ['th', 'ไทย'],
  ['ko', '한국어'],
  ['ja', '日本語'],
  ['it', 'Italiano'],
].map(([code, name, rtl = false]) => Object.freeze({ code, name, rtl })))

export const LANGUAGE_CODES = Object.freeze(LANGUAGES.map((l) => l.code))

// The languages a person can choose: English, and each language whose catalog
// is complete (src/i18n/shipped.json).
export const SHIPPED = Object.freeze([...shipped])

export const isLanguage = (code) => LANGUAGE_CODES.includes(code)
export const isShipped = (code) => SHIPPED.includes(code)

// The language a system tag means, or null for one RMA does not have.
// Adapted from Coucou's resolveLanguage (MIT, see THIRD-PARTY_NOTICES.md).
export function matchTag(tag) {
  const clean = String(tag ?? '').split(/[.@]/)[0].replaceAll('_', '-').toLowerCase()
  if (!clean || clean === 'c' || clean === 'posix') return null
  const exact = LANGUAGE_CODES.find((code) => code.toLowerCase() === clean)
  if (exact) return exact
  const [base, ...rest] = clean.split('-')
  if (base === 'zh') {
    // Script and region come before any extension: what follows a one-letter
    // subtag says nothing about which Chinese this is.
    const end = rest.findIndex((part) => part.length === 1)
    const parts = end < 0 ? rest : rest.slice(0, end)
    if (parts.includes('hant')) return 'zh-Hant'
    if (parts.includes('hans')) return 'zh-Hans'
    return parts.some((part) => part === 'tw' || part === 'hk' || part === 'mo') ? 'zh-Hant' : 'zh-Hans'
  }
  if (base === 'pt') return 'pt-BR'
  // Android's old code for Indonesian.
  if (base === 'in') return 'id'
  return LANGUAGE_CODES.find((code) => code === base) ?? null
}

// The language to show: the picked one when it is available, else the first of
// the system's languages that is, else English. An empty pick means System.
export function resolveLanguage(picked, system = [], available = LANGUAGE_CODES) {
  if (isLanguage(picked) && available.includes(picked)) return picked
  for (const tag of system) {
    const code = matchTag(tag)
    if (code && available.includes(code)) return code
  }
  return 'en'
}

// The system's languages as the webview knows them, most wanted first.
export function systemLanguages(nav = globalThis.navigator) {
  const list = [...(nav?.languages ?? [])]
  if (nav?.language && !list.includes(nav.language)) list.push(nav.language)
  return list
}
