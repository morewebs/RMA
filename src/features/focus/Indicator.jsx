// The running timer in the title bar: the time left, and the way to its page.
// It draws nothing while no session runs.

import { useEffect, useState } from 'react'
import { Pause, Timer } from '@phosphor-icons/react'
import { clock, phaseName, remainingSeconds } from './focus.js'
import { useFocus } from './use-focus.js'
import './focus.css'

export default function Indicator({ onOpen }) {
  const { state } = useFocus()
  const [, tick] = useState(0)
  const running = Boolean(state?.phase) && !state.paused
  useEffect(() => {
    if (!running) return undefined
    const timer = setInterval(() => tick((n) => n + 1), 1000)
    return () => clearInterval(timer)
  }, [running])
  if (!state?.phase) return null
  const name = `Focus timer: ${phaseName(state.phase)}${state.paused ? ', paused' : ''}`
  const Icon = state.paused ? Pause : Timer
  return (
    <button type="button" className="focus-indicator" title={name} aria-label={`${name}. Open`} onClick={onOpen}>
      <Icon size={14} aria-hidden="true" />
      <span>{clock(remainingSeconds(state))}</span>
    </button>
  )
}
