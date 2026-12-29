// What was deleted on a machine, newest first, and the way back for each.

import { useCallback, useEffect, useRef, useState } from 'react'
import { fileProblem } from './client.js'
import { EntryIcon } from './icons.jsx'
import { Loading } from './OpenFile.jsx'
import { parentOf, shortPath } from './paths.js'
import { choiceWord, namesWord, timeWord } from './rows.js'

export default function Bin({ client, machineName, home, phone, ask, restore, onEmpty }) {
  const box = useRef(null)
  const [state, setState] = useState({ binned: null, error: null })
  const [busy, setBusy] = useState(null)
  const read = useCallback((signal) => client.bin({ signal }).then(
    (binned) => { if (!signal?.aborted) setState({ binned, error: null }) },
    (error) => { if (!signal?.aborted) setState((was) => ({ ...was, error })) },
  ), [client])
  useEffect(() => {
    const stop = new AbortController()
    void read(stop.signal)
    return () => stop.abort()
  }, [read])
  const run = async (key, work) => {
    setBusy(key)
    try { await work() } finally { await read(); setBusy(null); box.current?.focus({ preventScroll: true }) }
  }
  const { binned, error } = state
  if (!binned) return error ? <p className="fm-note" role="alert">{fileProblem(error, machineName)}</p> : <Loading />
  return (
    <div className="fm-bin" role="region" aria-label="Bin" tabIndex={-1} ref={box}>
      {!binned.length ? <p className="fm-bin-none">The bin is empty.</p> : <div className="fm-bin-head">
        <p>What is deleted here stays until the bin is emptied.</p>
        <button type="button" className="fm-act" disabled={busy !== null} onClick={async () => {
          if (await ask({ kind: 'empty-bin' })) await run('all', onEmpty)
        }}>{busy === 'all' ? 'Emptying' : 'Empty the bin'}</button>
      </div>}
      <ul>
        {binned.map(({ id, at_ms: at, items }) => (
          <li key={id}>
            <EntryIcon entry={items[0]} size={phone ? 20 : 16} />
            <span className="fm-name pv" title={items.map((item) => item.name).join('\n')}><span>{namesWord(items)}</span></span>
            <span className="fm-bin-from pv" title={items[0].from}>{shortPath(parentOf(items[0].from) ?? items[0].from, home)}</span>
            <span className="fm-time">{timeWord(at)}</span>
            <button type="button" className="fm-act fm-act--quiet" disabled={busy !== null} aria-label={`Put ${choiceWord(items)} back`} onClick={() => run(id, () => restore(id))}>Put back</button>
          </li>
        ))}
      </ul>
    </div>
  )
}
