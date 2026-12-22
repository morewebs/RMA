// The second line of a chat row: what the chat is doing now, else why it
// stopped, else the last thing it said. The line keeps its slot once shown, so
// later words swap in place and never move a row.

import { useEffect, useMemo, useRef, useState } from 'react'
import { formatDate, t } from '../../i18n/index.js'
import { FINISH_MOMENT_MS } from './alerts.js'
import { liveFacts } from './live.js'
import { createPacer } from './pacer.js'
import './attention.css'

function lineOf(facts, step, status) {
  if (!facts) {
    return status === 'starting' || status === 'working' || status === 'running' ? { words: t('Working') } : { words: '' }
  }
  const { activity } = facts
  if (activity === 'thinking') return { words: t('Thinking') }
  if (activity === 'working') return { words: step?.text ?? '' }
  if (activity === 'limited') {
    const at = facts.limit.resetsAt
    const words = at ? t('Rate limited until {time}', { time: formatDate(at, { hour: '2-digit', minute: '2-digit' }) }) : t('Rate limited')
    return { words, tone: 'attention' }
  }
  if (activity === 'failed') return { words: facts.failure, tone: 'red' }
  return { words: facts.lastLine }
}

/**
 * `record` is the chat's loaded transcript when it has caught up with the list,
 * else null: a line read from a stale transcript would be about the past.
 */
export default function RowLive({ record, status }) {
  const facts = useMemo(
    () => (record ? liveFacts(record.timeline, record.status ?? status, { error: record.lastError }) : null),
    [record, status],
  )

  const [step, setStep] = useState(null)
  const pacer = useRef(null)
  pacer.current ??= createPacer({ show: setStep })
  const working = facts?.activity === 'working'
  useEffect(() => {
    if (working) pacer.current.push(facts.steps)
    else pacer.current.stop()
  }, [facts, working])
  useEffect(() => () => pacer.current.stop(), [])

  // The finished moment is for a turn seen to end here, not for an old one.
  const [fresh, setFresh] = useState(false)
  const was = useRef(null)
  const activity = facts?.activity ?? null
  useEffect(() => {
    const before = was.current
    if (activity) was.current = activity
    if (activity !== 'finished' || (before !== 'working' && before !== 'thinking')) {
      if (activity) setFresh(false)
      return undefined
    }
    setFresh(true)
    const timer = setTimeout(() => setFresh(false), FINISH_MOMENT_MS)
    return () => clearTimeout(timer)
  }, [activity])

  const { words, tone } = lineOf(facts, step, status)
  const shown = useRef(false)
  if (words) shown.current = true
  if (!shown.current) return null
  return (
    <span className="at-live" data-tone={fresh ? 'green' : tone}>
      <span className="at-live-words pv" key={words}>{words}</span>
    </span>
  )
}
