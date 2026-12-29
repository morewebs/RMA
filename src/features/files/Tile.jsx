// A picture in a folder of pictures. It loads when it comes near the screen.

import { useEffect, useRef, useState } from 'react'
import { Check, ImageSquare } from '@phosphor-icons/react'
import { isAway } from './client.js'
import { mimeOf } from './rows.js'

// A picture larger than this is not loaded only to be shown small.
const LARGEST = 6 * 1024 * 1024
const AT_ONCE = 4
const KEPT = 200
const AGAIN_MS = 5000
const urls = new Map()
const queue = []
let running = 0
const pump = () => {
  while (running < AT_ONCE && queue.length) {
    running += 1
    queue.pop()().finally(() => { running -= 1; pump() })
  }
}

export default function Tile({ row, load, chosen, onTick, ...props }) {
  const key = `${load.key}\n${row.name}\n${row.modified_ms}`
  const [url, setUrl] = useState(() => urls.get(key) ?? null)
  const [none, setNone] = useState(row.size > LARGEST)
  const ask = useRef(load)
  ask.current = load
  useEffect(() => {
    if (urls.has(key)) { setUrl(urls.get(key)); return undefined }
    if (row.size > LARGEST) return undefined
    const stop = new AbortController()
    let later = null
    const get = async () => {
      if (stop.signal.aborted) return
      try {
        const parts = await ask.current.read(row, stop.signal)
        const made = URL.createObjectURL(new Blob(parts, { type: mimeOf(row.name) }))
        urls.set(key, made)
        if (urls.size > KEPT) {
          const [oldest, gone] = urls.entries().next().value
          urls.delete(oldest)
          URL.revokeObjectURL(gone)
        }
        setUrl(made)
      } catch (err) {
        if (stop.signal.aborted) return
        if (isAway(err)) later = setTimeout(lineUp, AGAIN_MS)
        else setNone(true)
      }
    }
    const lineUp = () => { queue.push(get); pump() }
    lineUp()
    return () => { stop.abort(); clearTimeout(later); const at = queue.indexOf(get); if (at >= 0) queue.splice(at, 1) }
  }, [key, row])
  return (
    <div className="fm-tile" {...props} title={row.name} aria-label={row.name}>
      {url && !none ? <img className="pv" src={url} alt="" draggable={false} onError={() => setNone(true)} />
        : none ? <span className="fm-tile-none"><ImageSquare size={20} aria-hidden="true" /><span className="pv">{row.name}</span></span> : null}
      <span className="fm-mark" aria-hidden="true" onClick={(event) => { event.stopPropagation(); onTick() }}><span className="fm-tick" data-on={chosen || undefined}><Check size={11} weight="bold" /></span></span>
    </div>
  )
}
