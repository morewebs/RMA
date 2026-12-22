// What a language picker shows: System first, then the languages that ship,
// each in its own name. A stored pick that does not ship reads as System.

import { LANGUAGES, SHIPPED, resolveLanguage, systemLanguages } from './languages.js'
import { t } from './index.js'

export function languageOptions(picked, shipped = SHIPPED, resolved = resolveLanguage('', systemLanguages(), shipped)) {
  const own = LANGUAGES.find((l) => l.code === resolved)?.name
  return {
    items: [
      { id: '', name: t('System'), detail: own },
      ...LANGUAGES.filter((l) => shipped.includes(l.code)).map((l) => ({ id: l.code, name: l.name, lang: l.code })),
    ],
    selectedId: shipped.includes(picked) ? picked : '',
  }
}
