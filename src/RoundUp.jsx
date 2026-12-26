// The round-up: RMA has the bots look around now and then, and passes on only
// what needs the person. Which bots, how often, and what it lets through.

import { useCallback, useEffect, useState } from 'react'
import { PanelField, PanelFold, PanelPick, useSaving } from './bot-panel-parts.jsx'
import { relativeTime } from './relative-time.js'
import { consoleError } from './error-copy.js'
import { CADENCES, NEEDS_NEWER, ROUND_UP_MODES, cadenceId, cadenceName } from './routines.js'

export default function RoundUp({ api, bots, onSwept = null }) {
  const [kept, setKept] = useState(null)
  const [words, setWords] = useState('')
  const [said, setSaid] = useState('')
  const saving = useSaving()
  const take = useCallback((answer) => {
    const next = answer?.chief_of_staff ?? answer?.config ?? null
    if (!next) return
    setKept(next)
    setWords(String(next.instructions ?? ''))
  }, [])
  useEffect(() => {
    let live = true
    if (api?.ready) api.call('GET', '/chief-of-staff').then((answer) => live && take(answer)).catch(() => {})
    return () => { live = false }
  }, [api, take])
  if (!kept) return null

  const cadence = cadenceId(kept.cadence) ?? 'every_4_hours'
  const coverage = kept.coverage ?? {}
  const run = (work, done) => { setSaid(''); void saving.run(async () => { await work(); setSaid(done) }) }
  const setUp = (patch, done) => run(async () => take(await api.call('POST', '/chief-of-staff/set-up', { cadence, coverage, ...patch })), done)
  const turnOff = () => kept.enabled && run(async () => {
    const answer = await api.call('POST', '/chief-of-staff/set-up', { cadence, coverage, enabled: false })
    take(answer)
    // An older machine only knows how to turn it on.
    if (answer?.chief_of_staff?.enabled) throw consoleError(NEEDS_NEWER)
  }, 'Off.')
  const passed = (kept.closed_items ?? []).toSorted((a, b) => (b.recorded_at_ms ?? 0) - (a.recorded_at_ms ?? 0))
  const nameOf = (id) => bots.find((bot) => bot.config.id === id)?.config.name ?? id
  const ledger = (label, disposition, empty) => {
    const items = passed.filter((item) => (item.disposition === 'raised') === (disposition === 'raised'))
    return (
      <PanelFold label={`${label} (${items.length})`}>
        {items.length ? <ul className="bp-items">
          {items.map((item) => (
            <li key={item.id}><span><b className="pv">{item.title}</b><small className="pv rt-summary">{item.reason}</small><small>{nameOf(item.bot_id)} · {relativeTime(item.recorded_at_ms)}</small></span></li>
          ))}
        </ul> : <p className="bp-hint">{empty}</p>}
      </PanelFold>
    )
  }
  return (
    <section className="rt-roundup" aria-label="Round-up">
      <PanelFold label={<><b>Round-up</b><small>{kept.enabled ? cadenceName(kept.cadence) : 'Off'}</small></>}>
        <p className="bp-hint">RMA has your bots look around without changing anything, and passes on only what needs you.</p>
        <div className="rt-roundup-row">
          <PanelPick label="How often" value={kept.enabled ? cadence : 'off'} picker="round-up-when" disabled={saving.busy}
            items={[{ id: 'off', name: 'Off' }, ...CADENCES]} onChange={(id) => (id === 'off' ? turnOff() : setUp({ cadence: id }, 'Saved.'))} />
          <button type="button" className="bt-btn" disabled={saving.busy || !kept.enabled}
            onClick={() => run(async () => {
              const answer = await api.call('POST', '/chief-of-staff/sweep')
              take(answer)
              const count = answer?.swept_bot_ids?.length ?? 0
              await onSwept?.()
              if (!count) throw consoleError('No bot could look around just now.')
            }, 'Your bots are looking around now.')}>Round up now</button>
        </div>
        {bots.length > 0 && <div className="rt-coverage">
          {bots.map(({ config }) => (
            <div key={config.id}>
              <span className="pv">{config.name}</span>
              <PanelPick label={config.name} hidden value={coverage[config.id] ?? 'report_to_chief'} picker={`round-up-${config.id}`} disabled={saving.busy || !kept.enabled} items={ROUND_UP_MODES}
                onChange={(mode) => setUp({ coverage: { ...coverage, [config.id]: mode } }, 'Saved.')} />
            </div>
          ))}
        </div>}
        <PanelField label="What to pass on">
          <textarea className="pv" value={words} onChange={(event) => setWords(event.target.value)} />
        </PanelField>
        <div className="bp-form-foot rt-roundup-foot">
          <span className={saving.error ? undefined : 'is-said'} role={saving.error ? 'alert' : 'status'}>{saving.error ?? said}</span>
          <button type="button" className="bt-btn bt-btn--sm" disabled={saving.busy} onClick={() => run(async () => take(await api.call('POST', '/chief-of-staff/instructions/reset')), 'Back to the words it came with.')}>Use the original words</button>
          <button type="button" className="bt-btn bt-btn--sm bt-btn--primary" disabled={saving.busy || !words.trim() || words.trim() === String(kept.instructions ?? '').trim()}
            onClick={() => run(async () => take(await api.call('PUT', '/chief-of-staff/instructions', { instructions: words.trim() })), 'Saved.')}>Save words</button>
        </div>
        {ledger('Passed on, last 30 days', 'raised', 'Nothing yet.')}
        {ledger('Kept back, last 30 days', 'held_back', 'Nothing yet.')}
      </PanelFold>
    </section>
  )
}
