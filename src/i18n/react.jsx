// The React half of the language layer. The provider sits at the root and takes
// its tree as a function, so a change of language redraws it in place: nothing
// remounts, and drafts, scroll positions and open dialogs stay. A memo()
// component that shows copy calls useLanguage() to redraw with the rest, and a
// useMemo or useCallback whose result holds copy lists `lang`.

import { createContext, useContext, useMemo, useSyncExternalStore } from 'react'
import { direction, language, onLanguageChange } from './index.js'

const LanguageContext = createContext({ lang: 'en', dir: 'ltr' })

export function LanguageProvider({ children }) {
  const lang = useSyncExternalStore(onLanguageChange, language)
  const value = useMemo(() => ({ lang, dir: direction() }), [lang])
  return (
    <LanguageContext.Provider value={value}>
      {typeof children === 'function' ? children() : children}
    </LanguageContext.Provider>
  )
}

export const useLanguage = () => useContext(LanguageContext)
