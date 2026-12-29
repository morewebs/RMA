import { useCallback } from 'react'
import { wordsFor } from './page-machine.js'
import { useConsole } from './state/console.jsx'

/** `wordsFor` with the page this is drawn on. */
export function useHereWords() {
  const scoped = Boolean(useConsole()?.scopedMachine)
  return useCallback((text) => wordsFor(scoped, text), [scoped])
}
