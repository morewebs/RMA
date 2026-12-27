// The one place a routine is made or changed, whether it is opened from the
// bot or from Automations. Say it in a sentence and the time is read from it;
// everything it understood stands below, to be changed by hand.

import { useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { Check, Copy, Trash, X } from '@phosphor-icons/react'
import BotFace from './BotFace.jsx'
import BotSchedule from './BotSchedule.jsx'
import { PanelField, PanelPick, submitted, useSaving } from './bot-panel-parts.jsx'
import { newRequestId } from './api/daemon.js'
import { useDialog } from './dialog-focus.js'
import { consoleError, errorCopy } from './error-copy.js'
import {
  EVENTS, EVENT_NEEDS, SCHEDULES, STARTERS, TELL_SCHEDULES, draftOf, finishRoutine, lastRepository, localTimezone, nameFrom,
  needsAnEvent, newDraft, readAddress, readAnswer, readEvents, removeRoutine, saveRoutine, scheduleChoice,
} from './routines.js'
import { useBack } from './use-back.js'
import './devices.css'
import './routines.css'

const READ_AFTER = 450
const DOES = [
  { tells: false, name: 'Does it', note: 'It works on its own and writes what it did in a conversation of its own.' },
  { tells: true, name: 'Only tells you', note: 'It looks without changing anything, and speaks up when something needs you.' },
]

const OTHER = 'another repository'

/// What the machine can wait for, asked once an event is chosen: it looks for
/// the GitHub sign-in there.
function useEvents(api, wanted) {
  const [known, setKnown] = useState({ needs: {}, repositories: null, error: null })
  const [turn, setTurn] = useState(0)
  useEffect(() => {
    if (!wanted) return undefined
    let over = false
    readEvents(api).then((next) => ({ ...next, error: null }), (err) => ({ needs: {}, repositories: [], error: errorCopy(err) }))
      .then((next) => { if (!over) setKnown(next) })
    return () => { over = true }
  }, [api, wanted, turn])
  return { ...known, again: () => setTurn((now) => now + 1) }
}

/// Where the routine's repository is picked: one of the projects', or any
/// other, typed.
function RepositoryPick({ value, known, typing, onTyping, onChange }) {
  const input = useRef(null)
  useEffect(() => { if (typing) input.current?.focus() }, [typing])
  const names = [...new Set([...(known ?? []), value].filter(Boolean))]
  if (typing || (known && !names.length)) {
    return (
      <PanelField label="Repository on GitHub">
        <input ref={input} value={value} spellCheck={false} autoCapitalize="none" placeholder="owner/name" onChange={(event) => onChange(event.target.value)} />
      </PanelField>
    )
  }
  const items = names.length ? [...names.map((name) => ({ id: name, name })), { id: OTHER, name: 'Another repository…' }] : [{ id: '', name: 'Looking at your projects…' }]
  return (
    <PanelPick label="Repository on GitHub" value={value} picker="routine-repository" disabled={!names.length} items={items}
      onChange={(id) => { if (id === OTHER) { onTyping(); onChange('') } else onChange(id) }} />
  )
}

/// The address that starts a routine. It exists once the routine does.
function AddressField({ api, id }) {
  const [url, setUrl] = useState(undefined)
  const [said, setSaid] = useState('')
  const [armed, setArmed] = useState(false)
  useEffect(() => {
    if (!id) return undefined
    let over = false
    readAddress(api, id).then((next) => { if (!over) setUrl(next) }, (err) => { if (!over) setSaid(errorCopy(err)) })
    return () => { over = true }
  }, [api, id])
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(url)
      setSaid('Copied. Whoever has it can start this routine.')
    } catch {
      setSaid('It could not be copied. Select it and copy it by hand.')
    }
  }
  const renew = async () => {
    if (!armed) { setArmed(true); return }
    setArmed(false)
    try {
      setUrl(await readAddress(api, id, true))
      setSaid('This is the new address. The old one no longer works.')
    } catch (err) {
      setSaid(errorCopy(err))
    }
  }
  const waits = id ? url === null ? 'Open RMA on the bot\'s own computer to see it' : 'Loading…' : 'You get it when you save'
  return (
    <div className="bp-form-field">
      <span>Its web address</span>
      <div className="rt-address">
        <input readOnly value={url ?? ''} placeholder={waits} aria-label="Web address" spellCheck={false} onFocus={(event) => event.target.select()} />
        <button type="button" className="bp-icon" disabled={!url} aria-label="Copy the web address" title="Copy" onClick={() => void copy()}><Copy size={16} aria-hidden="true" /></button>
      </div>
      <small className="rt-event-note" aria-live="polite">{said || 'A program starts the routine by sending a POST request to it.'}
        {url && <button type="button" className="bp-link" onBlur={() => setArmed(false)} onClick={() => void renew()}>{armed ? 'Press again: the old one stops' : 'New address'}</button>}</small>
    </div>
  )
}

/// `bots` is given where the bot is still to be picked. `row` is the routine
/// to change, or null for a new one.
export default function RoutineEditor({ api, bot = null, bots = null, row: given = null, onSaved, onClose }) {
  const panelRef = useRef(null)
  // A new one with a web address stays open once saved, to show the address.
  const [row, setRow] = useState(given)
  const [saved, setSaved] = useState(null)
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
      const { tells, onEvent, event, schedule } = newDraft()
      const patch = { tells, onEvent, event, schedule, ...said }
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

  const events = useEvents(api, draft.onEvent)
  const event = draft.onEvent ? EVENTS.find((each) => each.id === draft.event) ?? null : null
  const [last] = useState(lastRepository)
  const [typing, setTyping] = useState(false)
  const repository = typing ? draft.repository : draft.repository || last || events.repositories?.[0] || ''
  const need = EVENT_NEEDS[events.needs[event?.id]] ?? null
  // What others write on GitHub would reach a bot that is never asked.
  const exposed = event?.github && !draft.tells && chosen?.config.permission_mode === 'full_access'

  const save = async () => {
    if (saved && saved === draft) { onClose(); return }
    let shows = null
    const done = await saving.run(async () => {
      // Pressed before the sentence was read: it is read first.
      const patch = await read()
      const next = { ...draft, repository, ...patch }
      // What starts it was read just now, so nobody has seen where yet.
      if (patch?.onEvent && !draft.onEvent) throw consoleError('Check what starts it, below, and add it.')
      const id = await saveRoutine(api, next, row)
      if (next.onEvent && next.event === 'address_called' && row?.event?.kind !== 'address_called') {
        shows = { next, row: { id, kind: 'routine', bot_id: next.bot, name: next.name || nameFrom(next.text), what: next.text, event: { kind: next.event, only_tells: next.tells, until: next.until }, enabled: true } }
      }
      await onSaved?.()
    })
    if (!done) return
    if (!shows) { onClose(); return }
    byHand.current = true
    setRow(shows.row)
    setDraft(shows.next)
    setSaved(shows.next)
  }
  const act = async (work) => {
    if (await saving.run(async () => { await work(); await onSaved?.() })) onClose()
  }
  const choice = scheduleChoice(draft)
  const chooseWhen = (id) => pick(id === 'event' ? { onEvent: true }
    : draft.tells ? { onEvent: false, cadence: id }
      : { onEvent: false, schedule: id === 'days' ? '0 9 * * 1-5' : id, timezone: localTimezone() })
  const title = given ? 'Edit routine' : 'New routine'
  const label = saving.busy ? 'Saving…' : saved && saved === draft ? 'Done' : !row ? 'Add routine' : needsAnEvent(row) ? 'Save and switch on' : 'Save'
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
            {bots && !given ? (
              <PanelPick label="Bot" value={draft.bot} picker="routine-bot" disabled={Boolean(row)} icon={chosen && <span className="rt-face"><BotFace botId={chosen.config.id} avatar={chosen.config.avatar} /></span>}
                items={bots.map((each) => ({ id: each.config.id, name: each.config.name, detail: `@${each.config.handle}` }))} onChange={(id) => set({ bot: id })} />
            ) : chosen && <p className="rt-who"><span className="rt-face"><BotFace botId={chosen.config.id} avatar={chosen.config.avatar} /></span><span className="pv">{botName}</span></p>}
            <div className="rt-say">
              <PanelField label="What should it do?">
                <textarea className="pv" data-dialog-initial="" value={draft.text} placeholder="Every weekday at 9, look at my open pull requests and tell me what is stuck"
                  onChange={(event) => set({ text: event.target.value })} />
              </PanelField>
              {!given && <div className="rt-starters" role="group" aria-label="Examples">
                {STARTERS.map((each) => <button key={each.name} type="button" onClick={() => { byHand.current = false; reading.current = { of: '', patch: null }; set({ text: each.text }) }}>{each.name}</button>)}
              </div>}
              {!given && <p className="rt-heard" aria-live="polite">{heard.line}</p>}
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
            <PanelPick label="When" value={choice} picker="routine-when" items={draft.tells ? TELL_SCHEDULES : SCHEDULES} onChange={chooseWhen} />
            {!draft.tells && choice === 'days' && <>
              <BotSchedule label="Days and time" fixed value={draft.schedule} onChange={(schedule) => pick({ schedule })} />
              {away && <p className="bp-hint">On {draft.timezone.replaceAll('_', ' ')} time.</p>}
            </>}
            {draft.onEvent && <>
              <div className="rt-event" data-pair={event?.repository ? '' : undefined}>
                <PanelPick label="What happens" value={draft.event} picker="routine-event" onChange={(id) => pick({ event: id })}
                  items={EVENTS.map(({ id, name }) => ({ id, name, detail: EVENT_NEEDS[events.needs[id]]?.short }))} />
                {event?.repository && <RepositoryPick value={repository} known={events.repositories} typing={typing} onTyping={() => setTyping(true)} onChange={(name) => pick({ repository: name })} />}
                <p className={`rt-event-note${events.error || need ? ' is-needed' : ''}`} aria-live="polite">{events.error ?? need?.line ?? event?.note ?? 'It starts within a few minutes of it, while RMA runs.'}
                  {need && <button type="button" className="bp-link" onClick={events.again}>Look again</button>}</p>
              </div>
              {event?.id === 'address_called' && <AddressField api={api} id={row?.event?.kind === 'address_called' ? row.id : null} />}
              {!draft.tells && <PanelField label="Stop when (optional)"><input value={draft.until} placeholder="The release is out" onChange={(change) => pick({ until: change.target.value })} /></PanelField>}
              {exposed && <p className="rt-event-note is-needed">{botName} does everything without asking, and here it reads what strangers write on GitHub. Only tells you is safer.</p>}
            </>}
          </div>
        </div>
        <div className="bp-form-foot rt-foot">
          {row && <button type="button" className="bp-remove" disabled={saving.busy} onBlur={() => setArmed(false)}
            onClick={() => (armed ? void act(() => removeRoutine(api, row)) : setArmed(true))}><Trash size={14} aria-hidden="true" />{armed ? 'Press again' : 'Delete'}</button>}
          {row?.kind === 'goal' && !needsAnEvent(row) && row.status !== 'completed' && row.band !== 'off_or_done' && (
            <button type="button" className="bt-btn bt-btn--sm" disabled={saving.busy} onClick={() => act(() => finishRoutine(api, row))}><Check size={14} aria-hidden="true" />Mark as done</button>
          )}
          <span role={saving.error ? 'alert' : undefined}>{saving.error}</span>
          {!(saved && saved === draft) && <button type="button" className="bt-btn bt-btn--sm" disabled={saving.busy} onClick={onClose}>Cancel</button>}
          <button type="submit" className="bt-btn bt-btn--sm bt-btn--primary" disabled={saving.busy || !draft.text.trim() || !draft.bot}>
            {label}
          </button>
        </div>
      </form>
    </div>,
    document.body,
  )
}
