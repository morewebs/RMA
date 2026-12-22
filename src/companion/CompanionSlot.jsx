import { useEffect, useRef, useState, useSyncExternalStore } from 'react'
import { t } from '../i18n/index.js'
import { subscribeUpdates, updateState } from '../updates.js'
import CompanionCanvas from './CompanionCanvas.jsx'
import { CompanionEngine } from './engine.js'
import { createPointerLink, followPageCursor } from './island-link.js'
import { companionCue, companionHub } from './live.js'
import { showsUpdateHint, updateInputs } from './update-hint.js'
import './companion.css'

/** One engine for as long as the component lives, hearing the console's events. */
export function useCompanionEngine(options) {
  const [engine] = useState(() => new CompanionEngine({ cue: companionCue, ...options }))
  useEffect(() => companionHub.attach(engine), [engine])
  return engine
}

// The update tint and its arrow, while a newer version waits.
export function useUpdateHint(engine, state, approvalPending = false) {
  const update = useSyncExternalStore(subscribeUpdates, updateState, updateState)
  const show = showsUpdateHint({ ...updateInputs(update), state, approvalPending })
  useEffect(() => { engine.setUpdateHint(show) }, [engine, show])
  return show
}

/**
 * The companion where a pointer can reach it: eyes that follow, a heart after
 * a rest, pokes until dizzy.
 */
export default function CompanionSlot({ size = 120, state = 'idle', look = null, label }) {
  const engine = useCompanionEngine()
  const button = useRef(null)
  const link = useRef(null)
  const rest = useRef(state)
  rest.current = state
  const [override, setOverride] = useState(null)
  useUpdateHint(engine, state)

  useEffect(() => { engine.setLook(look, engine.lookTarget !== null || look === null) }, [engine, look])

  useEffect(() => {
    const made = createPointerLink({
      engine,
      cue: companionCue,
      restState: () => rest.current,
      onView: () => setOverride('dizzy'),
      onRestore: () => setOverride(null),
    })
    link.current = made
    const stop = followPageCursor(engine, () => button.current?.getBoundingClientRect())
    return () => {
      stop()
      made.dispose()
    }
  }, [engine])

  return (
    <button
      ref={button}
      type="button"
      className="cmp-slot"
      style={{ width: size, height: size }}
      aria-label={label ?? t('Poke the companion')}
      onPointerMove={(event) => link.current?.hover(event.clientX, event.clientY)}
      onPointerLeave={() => link.current?.leave()}
      onClick={() => link.current?.poke()}
    >
      <CompanionCanvas
        engine={engine}
        size={size}
        overhang={Math.round(size * 0.35)}
        state={override ?? state}
        body={look?.body?.[0] ?? null}
        className="cmp-slot-canvas"
      />
    </button>
  )
}
