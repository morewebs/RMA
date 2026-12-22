// liveFacts() for a loaded chat record, worked out once per record: rows ask
// on every render, and a record only changes when its chat does.

import { liveFacts } from './live.js'

const cache = new WeakMap()

export function factsOf(record, status) {
  if (!record) return null
  const word = record.status ?? status
  const known = cache.get(record)
  if (known?.word === word) return known.facts
  const facts = liveFacts(record.timeline, word, { error: record.lastError })
  cache.set(record, { word, facts })
  return facts
}

/** The words a row's line would settle on, for a screen reader. */
export function spokenLine(facts) {
  if (!facts) return ''
  if (facts.activity === 'failed') return facts.failure
  return facts.lastLine || facts.steps.at(-1)?.text || ''
}
