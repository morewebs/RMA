// The island in a corner: the resting tile and its row, and, open, the face in
// front with the others around it.

import { useEffect, useRef, useState } from 'react'
import { t } from '../../../i18n/index.js'
import { motionAllowed } from '../../../workspace-motion.js'
import {
  RING_MS, STAGGER_MS, SWAP_MS, SWAP_WAIT_MS, arcPoints, bubbleCentres, homeCentre, swapEase, swapOrder, swapPoint,
} from '../corner.js'
import { slotColour } from '../colours.js'
import { slotName } from '../model.js'
import Face from './Face.jsx'

const BIG = 58
const SMALL = 24

const at = ({ x, y }) => ({ left: x, top: y })
const stateWords = () => ({ waiting: t('Needs you'), working: t('Working'), finished: t('Finished'), failed: t('Failed') })
const nameOf = (slot, bots) => {
  const word = stateWords()[slot.state]
  return word ? `${slotName(slot.id, bots)}, ${word}` : slotName(slot.id, bots)
}

export function Tile({ slot, others, position, prefs, bots, peek, onOpen, onPick }) {
  const centres = bubbleCentres(others.length, position)
  return (
    <div className="isl-corner">
      <button type="button" className={`isl-tile at-${position}`} aria-label={t('Open the island')}
        onClick={(event) => { if (event.detail === 0) onOpen() }}>
        {slot && <Face slot={slot} prefs={prefs} bots={bots} size={36} />}
      </button>
      {peek && others.map((other, i) => (
        <button key={other.id} type="button" className="isl-bubble" aria-label={nameOf(other, bots)}
          style={{ ...at(centres[i]), animationDelay: `${i * STAGGER_MS}ms` }}
          onPointerDown={() => onPick(other.id)}
          onClick={(event) => { if (event.detail === 0) { onPick(other.id); onOpen() } }}>
          <Face slot={other} prefs={prefs} bots={bots} size={22} />
        </button>
      ))}
    </div>
  )
}

/** `pending` is a face picked from the tile's row, swapped once open. */
export function Arc({ slot, others, position, size, prefs, bots, pending, onPending, onBlip, onChoose }) {
  const order = useRef([])
  // The arc keeps its order: the one leaving the corner takes the place left.
  const known = order.current.map((id) => others.find((o) => o.id === id)).filter(Boolean)
  const faces = [...known, ...others.filter((o) => !order.current.includes(o.id))]
  const points = arcPoints(faces.length, position, size)
  const home = homeCentre(position, size)
  const [swap, setSwap] = useState(null)
  const work = useRef({ timers: [], frame: 0, busy: false })

  useEffect(() => () => {
    work.current.timers.forEach(clearTimeout)
    cancelAnimationFrame(work.current.frame)
  }, [])

  const start = (other, index) => {
    if (work.current.busy || !slot) return
    onBlip()
    order.current = swapOrder(faces.map((f) => f.id), other.id, slot.id)
    if (!motionAllowed()) return onChoose(other)
    work.current.busy = true
    const moving = { incoming: other, outgoing: slot, index, t: 0, flying: false }
    setSwap(moving)
    // Its ring goes first, then the two fly, crossing.
    work.current.timers.push(setTimeout(() => {
      const from = performance.now()
      const step = () => {
        const share = (performance.now() - from) / SWAP_MS
        if (share < 1) {
          setSwap({ ...moving, flying: true, t: swapEase(share) })
          work.current.frame = requestAnimationFrame(step)
          return
        }
        work.current.busy = false
        setSwap(null)
        onChoose(other)
      }
      step()
    }, RING_MS))
  }

  useEffect(() => {
    if (!pending) return undefined
    const timer = setTimeout(() => {
      const index = faces.findIndex((f) => f.id === pending)
      onPending(null)
      if (index >= 0) start(faces[index], index)
    }, SWAP_WAIT_MS)
    return () => clearTimeout(timer)
  }, [pending])

  const flight = (share, from, to, grow) => {
    const scale = grow ? SMALL / BIG + (1 - SMALL / BIG) * share : 1 + (SMALL / BIG - 1) * share
    const p = swapPoint(share, from, to)
    return { ...at(p), transform: `translate(-50%, -50%) scale(${scale})` }
  }

  return (
    <div className="isl-arc">
      <svg className="isl-arc-line" viewBox={`0 0 ${size.w} ${size.h}`} aria-hidden="true">
        <polyline points={arcPoints(9, position, size).map((p) => `${p.x},${p.y}`).join(' ')} />
      </svg>
      {slot && !swap?.flying && (
        <span className="isl-home" style={at(home)}>
          <Face slot={slot} prefs={prefs} bots={bots} size={BIG} />
        </span>
      )}
      {faces.map((other, i) => {
        const leaving = swap?.incoming.id === other.id
        return (
          <button key={other.id} type="button" className={`isl-orbit${leaving ? ' is-leaving' : ''}`}
            style={{ ...at(points[i]), '--ring': slotColour(other.id, prefs.slotColours) }}
            aria-label={nameOf(other, bots)} onClick={() => start(other, i)}>
            <svg viewBox="0 0 40 40" aria-hidden="true">
              {/* Two halves from the top, so it draws itself down both sides. */}
              <path pathLength="100" d="M20 1a19 19 0 0 1 0 38" />
              <path pathLength="100" d="M20 1a19 19 0 0 0 0 38" />
            </svg>
            {!(leaving && swap.flying) && <Face slot={other} prefs={prefs} bots={bots} size={SMALL} />}
            <span className={`isl-orbit-name${other.id.startsWith('bot:') ? ' pv' : ''}`}>{slotName(other.id, bots)}</span>
          </button>
        )
      })}
      {swap?.flying && (
        <>
          <span className="isl-flyer" style={flight(swap.t, home, points[swap.index], false)}>
            <Face slot={swap.outgoing} prefs={prefs} bots={bots} size={BIG} />
          </span>
          <span className="isl-flyer" style={flight(swap.t, points[swap.index], home, true)}>
            <Face slot={swap.incoming} prefs={prefs} bots={bots} size={BIG} />
          </span>
        </>
      )}
    </div>
  )
}
