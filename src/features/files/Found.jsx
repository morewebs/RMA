// What a search found in the folders below, as lines under the folder's own.

import { useEffect, useState } from 'react'
import { fileProblem } from './client.js'
import { EntryIcon } from './icons.jsx'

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

export default function Found({ found, text, here, opened, phone, onOpen }) {
  const { busy, words, error, more } = found
  // Those of this folder are already among its rows.
  const matches = text ? found.matches : found.matches.filter((match) => match.path.includes('/'))
  if (error) return <p className="fm-foot-note" role="alert">{fileProblem(error)}</p>
  if (!matches.length) {
    if (busy) return <p className="fm-foot-note" role="status">Searching the folders below</p>
    return <p className="fm-foot-note" role="status">{text ? `No file here or below says “${words}”.` : here ? 'Nothing more in the folders below.' : `Nothing here or below is named “${words}”.`}</p>
  }
  return (
    <div className="fm-found fm-foot-note" data-busy={busy || undefined}>
      <h3>{text ? 'Lines in files' : 'In the folders below'}</h3>
      {matches.map((match) => {
        const at = match.path.lastIndexOf('/')
        const name = match.path.slice(at + 1)
        const address = match.line ? `${match.path}:${match.line}` : match.path
        return (
          <button type="button" key={address} className="fm-hit" data-open={opened === address || undefined} onClick={() => onOpen(match, address)}>
            <EntryIcon entry={{ name, folder: match.folder }} size={phone ? 20 : 16} />
            <span className="fm-hit-words">
              <span className="pv"><bdi>{name}</bdi>{match.line ? <small>line {match.line}</small> : null}{at > 0 && <small dir="ltr">{match.path.slice(0, at)}</small>}</span>
              {match.text && <code className="pv" dir="ltr">{match.text.trim()}</code>}
            </span>
          </button>
        )
      })}
      {more && <p className="fm-quiet">There are more. Add a word to narrow it down.</p>}
    </div>
  )
}
