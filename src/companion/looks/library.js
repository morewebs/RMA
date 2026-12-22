// The console's one collection of looks, and their names on screen.

import { language, t } from '../../i18n/index.js'
import { BUILTIN_FILES, BUILTIN_NAMES } from './builtin/index.js'
import { createLooks } from './collection.js'

export const looks = createLooks(BUILTIN_FILES)

export function lookName(id) {
  const look = looks.find(id)
  if (!look) return id
  if (Object.hasOwn(BUILTIN_NAMES, id) && look.name === BUILTIN_FILES.find((f) => f.id === id)?.name) return t(BUILTIN_NAMES[id])
  return look.names[language()] ?? look.name
}

export const hasLook = (id) => looks.find(id) != null
