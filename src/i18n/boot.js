// The language layer as the built console uses it: catalogs as separate
// chunks, the saved preference, and the window's own events. Entry points and
// the language picker import from here; copy imports from index.js.

import { loadPrefs, savePrefs } from '../settings.js'
import * as i18n from './index.js'

// English is the source, so a catalog chunk loads only for another language.
i18n.setCatalogs(import.meta.glob('./catalogs/*.json'))

export const bootLanguage = ({ windowKind = null } = {}) =>
  i18n.bootLanguage({
    win: window,
    readPrefs: loadPrefs,
    windowKind,
    search: window.location.search,
    dev: import.meta.env.DEV,
  })

export const chooseLanguage = (picked) => i18n.chooseLanguage(picked, { save: savePrefs })
