import { useEffect, useState } from 'react'
import CompanionCanvas from './CompanionCanvas.jsx'
import { desktopDances } from './dance.js'
import { CompanionEngine } from './engine.js'
import './companion.css'

/**
 * A small companion in one flat colour, for a session face or a now-playing
 * chip. `size` is the body; the canvas is wider and sits centred on it.
 * `dancing` says music plays: it dances only in a state that does.
 */
export default function MiniFace({ size = 24, color, state = 'idle', emote = null, dancing = false }) {
  const [engine] = useState(() => new CompanionEngine({ mini: true }))
  useEffect(() => { engine.setPermanentEmote(emote) }, [engine, emote])
  const canvas = Math.round(size / 0.6)
  return (
    <span className="cmp-mini" style={{ width: size, height: size }}>
      <CompanionCanvas
        engine={engine}
        size={canvas}
        body={color}
        state={state}
        dancing={desktopDances({ playing: dancing, state })}
        className="cmp-mini-canvas"
      />
    </span>
  )
}
