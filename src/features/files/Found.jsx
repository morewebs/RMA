// What a search found in the folders below, as lines under the folder's own.

import { fileProblem } from './client.js'
import { EntryIcon } from './icons.jsx'

// Up and down go through the lines, and out of them at the top.
const walk = (event, onLeave) => {
  const by = { ArrowDown: 1, ArrowUp: -1 }[event.key]
  if (!by || event.ctrlKey || event.metaKey || event.altKey) return
  const hits = [...event.currentTarget.querySelectorAll('.fm-hit')]
  const next = hits.indexOf(event.target) + by
  event.preventDefault()
  event.stopPropagation()
  if (next < 0) onLeave()
  else hits[next]?.focus()
}

export default function Found({ found, text, here, machineName, opened, phone, onOpen, onLeave }) {
  const { busy, words, error, more } = found
  // Those of this folder are already among its rows.
  const matches = text ? found.matches : found.matches.filter((match) => match.path.includes('/'))
  if (error) return <p className="fm-foot-note" role="alert">{fileProblem(error, machineName)}</p>
  if (!matches.length) {
    if (busy) return <p className="fm-foot-note" role="status">Searching the folders below</p>
    return <p className="fm-foot-note" role="status">{text ? `No file here or below says “${words}”.` : here ? 'Nothing more in the folders below.' : `Nothing here or below is named “${words}”.`}</p>
  }
  return (
    <div className="fm-found fm-foot-note" data-busy={busy || undefined} onKeyDown={(event) => walk(event, onLeave)}>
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
