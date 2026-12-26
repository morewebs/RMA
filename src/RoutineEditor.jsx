// The one place a routine is made or changed, whether it is opened from the
// bot or from Automations. Say it in a sentence and the time is read from it;
// everything it understood stands below, to be changed by hand.

import { useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { Check, Trash, X } from '@phosphor-icons/react'
import BotFace from './BotFace.jsx'
import BotSchedule from './BotSchedule.jsx'
import { PanelField, PanelPick, submitted, useSaving } from './bot-panel-parts.jsx'
import { newRequestId } from './api/daemon.js'
import { useDialog } from './dialog-focus.js'
import {
  CADENCES, EVENT_SOURCES, SCHEDULES, STARTERS, draftOf, finishRoutine, localTimezone, nameFrom, newDraft, readAnswer,
  removeRoutine, saveRoutine, scheduleChoice,
} from './routines.js'
import { useBack } from './use-back.js'
import './devices.css'
import './routines.css'

const READ_AFTER = 450
const DOES = [
  { tells: false, name: 'Does it', note: 'It works on its own and writes what it did in a conversation of its own.' },
  { tells: true, name: 'Only tells you', note: 'It looks without changing anything, and speaks up when something needs you.' },
]

/// `bots` is given where the bot is still to be picked. `row` is the routine
/// to change, or null for a new one.
export default function RoutineEditor({ api, bot = null, bots = null, row = null, onSaved, onConnect = null, onClose }) {
  const panelRef = useRef(null)
  const [draft, setDraft] = useState(() => (row ? draftOf(row) : newDraft(bot?.config.id ?? (bots?.length === 1 ? bots[0].config.id : ''))))
  const [heard, setHeard] = useState({ line: '' })
  const [armed, setArmed] = useState(false)
  const saving = useSaving()
  useBack(true, onClose)
  useDialog(panelRef, onClose, { open: true, esc: true })

  // What the person set by hand is not taken back by a sentence.
  const byHand = useRef(Boolean(row))
  const reading = useRef({ of: '', patch: null })
  const set = (patch) => { saving.setError(null); setDraft((now) => ({ ...now, ...patch })) }
  const pick = (patch) => { byHand.current = true; setHeard({ line: '' }); set(patch) }
  const chosen = bot ?? bots?.find((each) => each.config.id === draft.bot) ?? null
  const botName = chosen?.config.name ?? 'This bot'

  /// What the sentence says about time, asked once for each sentence.
  const read = () => {
    const sentence = draft.text.trim()
    const of = `${draft.bot} ${sentence}`
    if (byHand.current || !sentence) return null
    if (reading.current.of === of) return reading.current.patch
    const asked = { of, patch: null }
    reading.current = asked
    asked.patch = api.call('POST', '/routines/read', {
      bot_id: draft.bot || null, sentence, timezone: localTimezone(), request_id: newRequestId(),
    }).then((outcome) => {
      if (reading.current !== asked || byHand.current) return null
      const { patch: said, ...answer } = readAnswer(outcome, botName)
      // A sentence that says nothing about time undoes what the last one said.
      const { tells, onEvent, schedule } = newDraft()
      const patch = { tells, onEvent, schedule, ...said }
      setHeard(answer)
      setDraft((now) => ({ ...now, ...patch }))
      return patch
    }).catch(() => null)
    return asked.patch
  }
  useEffect(() => {
    if (row || !draft.text.trim()) { setHeard({ line: '' }); return undefined }
    const timer = setTimeout(read, READ_AFTER)
    return () => clearTimeout(timer)
    // The sentence and the bot are what is read; the rest follows from them.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [draft.text, draft.bot])

  const save = async () => {
    const done = await saving.run(async () => {
      // Pressed before the sentence was read: it is read first.
      const patch = await read()
      await saveRoutine(api, { ...draft, ...patch }, row)
      await onSaved?.()
    })
    if (done) onClose()
  }
  const act = async (work) => {
    if (await saving.run(async () => { await work(); await onSaved?.() })) onClose()
  }
  const choice = scheduleChoice(draft)
  const chooseWhen = (id) => pick(id === 'event' ? { onEvent: true } : { onEvent: false, schedule: id === 'days' ? '0 9 * * 1-5' : id, timezone: localTimezone() })
  const title = row ? 'Edit routine' : 'New routine'
  const does = DOES.find((each) => each.tells === draft.tells)
  const away = draft.timezone !== localTimezone()

  return createPortal(
    <div className="dv-modal-backdrop" onMouseDown={(event) => { if (event.target === event.currentTarget) onClose() }}>
      <form ref={panelRef} className="dv-modal bt-modal rt-editor" role="dialog" aria-modal="true" aria-label={title} tabIndex={-1} onSubmit={submitted(save)}>
        <div className="dv-modal-head">
          <h2 className="dv-modal-title">{title}</h2>
          <button type="button" className="dv-modal-close" onClick={onClose} title="Close" aria-label="Close"><X size={14} weight="bold" /></button>
        </div>
        <div className="bt-modal-body">
          <div className="bp-form rt-form">
            {bots && !row ? (
              <PanelPick label="Bot" value={draft.bot} picker="routine-bot" icon={chosen && <span className="rt-face"><BotFace botId={chosen.config.id} avatar={chosen.config.avatar} /></span>}
                items={bots.map((each) => ({ id: each.config.id, name: each.config.name, detail: `@${each.config.handle}` }))} onChange={(id) => set({ bot: id })} />
            ) : chosen && <p className="rt-who"><span className="rt-face"><BotFace botId={chosen.config.id} avatar={chosen.config.avatar} /></span><span className="pv">{botName}</span></p>}
            <div className="rt-say">
              <PanelField label="What should it do?">
                <textarea className="pv" data-dialog-initial="" value={draft.text} placeholder="Every weekday at 9, look at my open pull requests and tell me what is stuck"
                  onChange={(event) => set({ text: event.target.value })} />
              </PanelField>
              {!row && <div className="rt-starters" role="group" aria-label="Examples">
                {STARTERS.map((each) => <button key={each.name} type="button" onClick={() => { byHand.current = false; reading.current = { of: '', patch: null }; set({ text: each.text }) }}>{each.name}</button>)}
              </div>}
              {!row && <p className="rt-heard" aria-live="polite">{heard.line}{heard.connect && onConnect && <button type="button" className="bp-link" onClick={() => onConnect(draft.bot)}>Connect it</button>}</p>}
            </div>
            <PanelField label="Name">
              <input value={draft.name} maxLength={80} placeholder={nameFrom(draft.text) || 'Named after what it does'} onChange={(event) => set({ name: event.target.value })} />
            </PanelField>
            <div className="bp-form-field">
              <div className="bp-choice" role="radiogroup" aria-label="What it does">
                {DOES.map((each) => (
                  <button key={each.name} type="button" role="radio" aria-checked={draft.tells === each.tells} onClick={() => pick({ tells: each.tells })}>{each.name}</button>
                ))}
              </div>
              <small className="rt-does">{does.note}</small>
            </div>
            {draft.tells
              ? <PanelPick label="When" value={draft.cadence} picker="routine-when" items={CADENCES} onChange={(cadence) => pick({ cadence })} />
              : <PanelPick label="When" value={choice} picker="routine-when" items={SCHEDULES} onChange={chooseWhen} />}
            {!draft.tells && choice === 'days' && <>
              <BotSchedule label="Days and time" fixed value={draft.schedule} onChange={(schedule) => pick({ schedule })} />
              {away && <p className="bp-hint">On {draft.timezone.replaceAll('_', ' ')} time.</p>}
            </>}
            {!draft.tells && draft.onEvent && <>
              <p className="bp-notice">RMA keeps this, but nothing starts it by itself yet. To start work from a webhook today, make a rule in Automations.</p>
              <PanelPick label="From" value={draft.source} picker="routine-source" items={EVENT_SOURCES.map(({ id, name }) => ({ id, name }))}
                onChange={(source) => pick({ source, event: EVENT_SOURCES.find((each) => each.id === source).event })} />
              <PanelField label="What happens there"><input value={draft.event} spellCheck={false} placeholder="pull_request.opened" onChange={(event) => pick({ event: event.target.value })} /></PanelField>
              <PanelField label="Stop when (optional)"><input value={draft.until} placeholder="The release is out" onChange={(event) => pick({ until: event.target.value })} /></PanelField>
            </>}
          </div>
        </div>
        <div className="bp-form-foot rt-foot">
          {row && <button type="button" className="bp-remove" disabled={saving.busy} onBlur={() => setArmed(false)}
            onClick={() => (armed ? void act(() => removeRoutine(api, row)) : setArmed(true))}><Trash size={14} aria-hidden="true" />{armed ? 'Press again' : 'Delete'}</button>}
          {row?.kind === 'goal' && row.status !== 'completed' && row.band !== 'off_or_done' && (
            <button type="button" className="bt-btn bt-btn--sm" disabled={saving.busy} onClick={() => act(() => finishRoutine(api, row))}><Check size={14} aria-hidden="true" />Mark as done</button>
          )}
          <span role={saving.error ? 'alert' : undefined}>{saving.error}</span>
          <button type="button" className="bt-btn bt-btn--sm" disabled={saving.busy} onClick={onClose}>Cancel</button>
          <button type="submit" className="bt-btn bt-btn--sm bt-btn--primary" disabled={saving.busy || !draft.text.trim() || !draft.bot}>
            {saving.busy ? 'Saving…' : row ? 'Save' : 'Add routine'}
          </button>
        </div>
      </form>
    </div>,
    document.body,
  )
}
