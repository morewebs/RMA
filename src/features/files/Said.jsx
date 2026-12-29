// What was just done on a phone, with its way back: one line at the foot,
// where it covers nothing.

import { useEffect } from 'react'
import { X } from '@phosphor-icons/react'

const SHOWN_MS = 8000

export default function Said({ said, onDone }) {
  useEffect(() => {
    if (!said || said.sticky) return undefined
    const timer = setTimeout(onDone, said.duration ?? SHOWN_MS)
    return () => clearTimeout(timer)
  }, [said, onDone])
  return (
    <div className="fm-said" role="status">
      {said && <>
        <span className="fm-foot-says" data-bad={said.tone === 'red' || undefined}><span className="pv">{said.title}</span>{said.body && <small className="pv">{said.body}</small>}</span>
        {said.actions?.map(({ label, run }) => <button type="button" className="fm-act fm-act--quiet" key={label} onClick={() => { onDone(); run() }}>{label}</button>)}
        <button type="button" className="fm-btn" aria-label="Dismiss" onClick={onDone}><X size={18} /></button>
      </>}
    </div>
  )
}
