import { useId, useRef, useState } from 'react'
import { Code, ListBullets } from '@phosphor-icons/react'
import {
  AUTO_SCHEDULE,
  DEFAULT_FIXED_SCHEDULE,
  SCHEDULE_DAYS,
  WEEK_ORDER,
  WEEKDAYS,
  parseBotSchedule,
  summarizeBotSchedule,
  writeBotSchedule,
} from './bot-schedule.js'

const MODES = [
  ['auto', 'Auto'],
  ['fixed', 'Set time'],
  ['off', 'Off'],
]

/// `fixed`: only the days and the time, for a routine that always has them.
export default function BotSchedule({ label, value, onChange, fixed = false }) {
  const id = useId()
  const [editingCron, setEditingCron] = useState(false)
  const lastFixed = useRef(null)
  const lastCustom = useRef(null)
  const schedule = parseBotSchedule(value)
  const { mode, time, days } = schedule
  const custom = mode === 'fixed' && (editingCron || schedule.custom)

  const chooseMode = (next) => {
    if (mode === 'fixed') {
      if (custom) lastCustom.current = value
      else lastFixed.current = value
    }
    setEditingCron(false)
    onChange(next === 'auto' ? AUTO_SCHEDULE : next === 'off' ? null : lastFixed.current ?? DEFAULT_FIXED_SCHEDULE)
  }

  return (
    <section className="bt-schedule" data-fixed={fixed || undefined} aria-labelledby={fixed ? undefined : `${id}-label`} aria-label={fixed ? label : undefined}>
      {!fixed && <div className="bt-schedule-head">
        <h3 id={`${id}-label`}>{label}</h3>
        <div className="bt-schedule-modes" role="radiogroup" aria-labelledby={`${id}-label`}>
          {MODES.map(([value, name]) => (
            <label key={value}>
              <input type="radio" name={id} value={value} checked={mode === value} onChange={() => chooseMode(value)} />
              <span>{name}</span>
            </label>
          ))}
        </div>
      </div>}
      {mode === 'fixed' && <div className="bt-schedule-editor">
        {custom ? (
          <label className="bt-field">
            <span>Cron expression</span>
            <input type="text" className="bt-mono-input" spellCheck={false} autoComplete="off"
              value={value ?? ''} onChange={(e) => {
                setEditingCron(true)
                onChange(e.target.value)
              }} placeholder="0 9 * * 1-5" aria-describedby={`${id}-hint`} />
            <small className="bt-field-note" id={`${id}-hint`}>Minute · Hour · Day of month · Month · Day of week</small>
          </label>
        ) : <>
          <div className="bt-schedule-quick" role="group" aria-label="Common schedules">
            <button type="button" onClick={() => onChange(writeBotSchedule(time, WEEK_ORDER))}>Every day</button>
            <button type="button" onClick={() => onChange(writeBotSchedule(time, WEEKDAYS))}>Weekdays</button>
          </div>
          <div className="bt-schedule-days" role="group" aria-label="Days of the week">
            {WEEK_ORDER.map((day) => {
              const selected = days.includes(day)
              const last = selected && days.length === 1
              return (
                <button key={day} type="button" aria-label={SCHEDULE_DAYS[day]}
                  aria-pressed={selected} aria-disabled={last || undefined}
                  onClick={() => {
                    if (last) return
                    const next = selected ? days.filter((d) => d !== day) : [...days, day]
                    onChange(writeBotSchedule(time, next))
                  }}>
                  {SCHEDULE_DAYS[day].slice(0, 3)}
                </button>
              )
            })}
          </div>
          <label className="bt-field bt-schedule-time">
            <span>Time of day</span>
            <input type="time" value={time} onChange={(e) => {
              if (e.target.value) onChange(writeBotSchedule(e.target.value, days))
            }} />
          </label>
        </>}
        <div className="bt-schedule-foot">
          <span className="bt-field-note" aria-live="polite">{custom ? '' : summarizeBotSchedule(schedule)}</span>
          <button type="button" className="bt-schedule-source" onClick={() => {
            if (custom) lastCustom.current = value
            else lastFixed.current = value
            setEditingCron(!custom)
            onChange(custom ? lastFixed.current ?? (schedule.custom ? DEFAULT_FIXED_SCHEDULE : value)
              : lastCustom.current ?? value)
          }}>
            {custom ? <ListBullets size={14} aria-hidden="true" /> : <Code size={14} aria-hidden="true" />}
            {custom ? 'Use day and time' : 'Use custom cron'}
          </button>
        </div>
      </div>}
    </section>
  )
}
