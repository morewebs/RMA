import { useCallback, useEffect, useRef, useState } from 'react'
import { LEAST, QUIET, createMessageSearch, narrowHits } from './message-search.js'
import { wanted } from './text-match.js'

// Searches messages while `typed` stands in the field. The sources are read
// when a search starts; only another set of them starts it over.
export function useMessageSearch(typed, sources) {
  const [state, setState] = useState(QUIET)
  const [tries, setTries] = useState(0)
  const search = useRef(null)
  search.current ??= createMessageSearch(setState)
  const latest = useRef(sources)
  latest.current = sources
  const which = sources.map(({ id }) => id).join('|')
  useEffect(() => {
    search.current.look(typed.trim(), latest.current)
  }, [typed, which, tries])
  useEffect(() => () => search.current.stop(), [])
  const retry = useCallback(() => setTries((count) => count + 1), [])
  // The words changed and their search starts after this render: until then
  // the rows on screen are the old ones that still match.
  const words = typed.trim()
  if (state.typed === words) return [state, retry]
  if (!sources.length || !wanted(words, LEAST)) return [QUIET, retry]
  return [{ ...QUIET, typed: words, hits: narrowHits(state.hits, words), searching: true }, retry]
}
