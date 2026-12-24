import { useId, useState } from 'react'
import { errorCopy } from '../../error-copy.js'
import Toggle from '../../Toggle.jsx'
import FocusCard from './FocusCard.jsx'
import { focusAvailable } from './focus-ipc.js'
import { rows } from './settings.js'
import { useFocus } from './use-focus.js'

const [enabledRow, workRow, restRow] = rows

function Duration({ row, value, onChange, disabled, pending }) {
  const id = useId()
  return (
    <>
      <div>
        <label className="pn-name" htmlFor={id}>{row.label}</label>
        <div className="pn-detail" id={`${id}-detail`}>{row.detail}</div>
      </div>
      <input
        id={id}
        aria-describedby={`${id}-detail`}
        className="focus-length"
        type="number"
        min={1}
        max={60}
        step={1}
        value={value}
        disabled={disabled}
        readOnly={pending}
        onChange={(event) => onChange(event.currentTarget.value)}
      />
    </>
  )
}

function minutes(text, saved) {
  return text == null || text === '' ? saved : Math.min(60, Math.max(1, Math.trunc(Number(text))))
}

function FocusSettings() {
  const { state, error, pending, dispatch, retry } = useFocus()
  const [work, setWork] = useState(null)
  const [rest, setRest] = useState(null)
  const dirty = work != null || rest != null
  const changeEnabled = () => dispatch('set', { ...state, enabled: !state.enabled })
  const saveLengths = async (event) => {
    event.preventDefault()
    if (!state || pending || !dirty) return
    const saved = await dispatch('set', {
      enabled: state.enabled,
      workMinutes: minutes(work, state.workMinutes),
      restMinutes: minutes(rest, state.restMinutes),
    })
    if (saved) {
      setWork(null)
      setRest(null)
    }
  }
  return (
    <div className="focus-settings">
      <div className="pn-list pn-list--tight">
        <div className="pn-row" data-stg="focus-on">
          <div>
            <div className="pn-name">{enabledRow.label}</div>
            <div className="pn-detail">{enabledRow.detail}</div>
          </div>
          <Toggle label={enabledRow.label} checked={state?.enabled ?? false} onChange={changeEnabled} disabled={!state} pending={pending} />
        </div>
        <FocusCard state={state} onAction={dispatch} pending={pending} unavailable={!focusAvailable || Boolean(error)} />
      </div>
      <form className="pn-list pn-list--tight" noValidate onSubmit={saveLengths}>
        <div className="pn-row" data-stg="focus-work">
          <Duration row={workRow} value={work ?? state?.workMinutes ?? 25} onChange={setWork} disabled={!state} pending={pending} />
        </div>
        <div className="pn-row" data-stg="focus-rest">
          <Duration row={restRow} value={rest ?? state?.restMinutes ?? 5} onChange={setRest} disabled={!state} pending={pending} />
        </div>
        <div className="pn-row">
          <div className="pn-detail">1 to 60 minutes. Changes apply from the next phase.</div>
          <button className="pn-btn" type="submit" disabled={!state} aria-disabled={pending || !dirty}>Save lengths</button>
        </div>
      </form>
      <div className="focus-feedback">
        <div className="pn-detail" role="status">{error ? errorCopy(error) : !focusAvailable ? 'The Focus timer is available in the desktop app.' : null}</div>
        {error && !state && <button className="pn-btn" type="button" onClick={retry}>Retry</button>}
      </div>
    </div>
  )
}

export default {
  focus: FocusSettings,
}
