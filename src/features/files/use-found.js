// A search in a folder and the folders below it, started once the typing rests.

import { useEffect, useState } from 'react'

const WAIT_MS = 250

export function useFound(client, folder, words, text) {
  const wanted = words.trim().length >= 2 && folder ? `${folder}\n${text}\n${words.trim()}` : null
  const [state, setState] = useState({ key: null, matches: [], more: false, error: null })
  useEffect(() => {
    if (!wanted) return undefined
    const stop = new AbortController()
    const timer = setTimeout(() => {
      client.find(folder, words.trim(), text, { signal: stop.signal }).then(
        ({ matches, more }) => { if (!stop.signal.aborted) setState({ key: wanted, matches, more, error: null }) },
        (error) => { if (!stop.signal.aborted) setState({ key: wanted, matches: [], more: false, error }) },
      )
    }, WAIT_MS)
    return () => { clearTimeout(timer); stop.abort() }
  }, [client, folder, words, text, wanted])
  if (!wanted) return null
  // The last answer stays while the next is on its way, so the lines do not blink.
  return { ...state, busy: state.key !== wanted, words: words.trim() }
}
