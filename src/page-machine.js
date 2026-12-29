import { createContext, useContext } from 'react'

/** Set by <PageMachine>: the machines a page can be about, and the chosen one. */
export const PageMachineContext = createContext(null)

/** The other machine a page is about, or null when it is the console's own. */
export function usePageMachine() {
  const page = useContext(PageMachineContext)
  return page?.scoped ? page.chosen.id : null
}

/**
 * Words that say "this computer", right for the page they are on: a page about
 * another machine means the machine its heading names.
 */
export function wordsFor(scoped, text) {
  return scoped && typeof text === 'string' ? text.replace(/\b(t|T)his computer\b/g, '$1his machine') : text
}
