import { useEffect, useId, useState } from 'react'
import { errorCopy } from '../../error-copy.js'
import { t } from '../../i18n/index.js'
import Toggle from '../../Toggle.jsx'
import { clampAutoFold, clampFoldAway } from './geometry.js'
import { DEFAULT_PREFS, readPrefs, savePrefs, settingsAvailable } from './island-ipc.js'
import { rows } from './settings.js'
import './island-settings.css'

const [onRow, hoverRow, hideRow, foldAwayRow, autoFoldRow] = rows

function Words({ row, htmlFor, detailId }) {
  const Name = htmlFor ? 'label' : 'div'
  return (
    <div>
      <Name className="pn-name" htmlFor={htmlFor}>{t(row.label)}</Name>
      <div className="pn-detail" id={detailId}>{t(row.detail)}</div>
    </div>
  )
}

// Kept as typed until the field is left or Enter is pressed, then held to range.
function NumberRow({ row, value, clamp, min, max, disabled, onSave }) {
  const id = useId()
  const [draft, setDraft] = useState(null)
  const commit = () => {
    if (draft === null) return
    const next = clamp(draft)
    setDraft(null)
    if (next !== value) onSave(next)
  }
  return (
    <>
      <Words row={row} htmlFor={id} detailId={`${id}-detail`} />
      <input id={id} className="isl-number" type="number" min={min} max={max} step={1}
        aria-describedby={`${id}-detail`} disabled={disabled} value={draft ?? value}
        onChange={(event) => setDraft(event.currentTarget.value)} onBlur={commit}
        onKeyDown={(event) => { if (event.key === 'Enter') commit() }} />
    </>
  )
}

function IslandSettings() {
  const [prefs, setPrefs] = useState(null)
  const [error, setError] = useState(null)
  const [pending, setPending] = useState(false)

  useEffect(() => {
    if (!settingsAvailable) return undefined
    let gone = false
    readPrefs().then((value) => { if (!gone) setPrefs(value) }, (err) => { if (!gone) setError(errorCopy(err)) })
    return () => { gone = true }
  }, [])

  const save = async (patch) => {
    setPending(true)
    setError(null)
    try {
      setPrefs(await savePrefs(patch))
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setPending(false)
    }
  }

  const shown = prefs ?? DEFAULT_PREFS
  const off = !prefs
  const toggle = (row, key) => (
    <>
      <Words row={row} />
      <Toggle label={t(row.label)} checked={shown[key]} disabled={off} pending={pending}
        onChange={() => save({ [key]: !shown[key] })} />
    </>
  )

  return (
    <>
      <div className="pn-list pn-list--tight">
        <div className="pn-row" data-stg="island-on">{toggle(onRow, 'enabled')}</div>
      </div>
      <div className="pn-list pn-list--tight">
        <div className="pn-row" data-stg="island-hover">{toggle(hoverRow, 'openOnHover')}</div>
        <div className="pn-row" data-stg="island-hide">{toggle(hideRow, 'hideWhenFolded')}</div>
        <div className="pn-row" data-stg="island-fold-away">
          <NumberRow row={foldAwayRow} value={shown.foldAwayMinutes} clamp={clampFoldAway} min={1} max={1440}
            disabled={off} onSave={(foldAwayMinutes) => save({ foldAwayMinutes })} />
        </div>
        <div className="pn-row" data-stg="island-auto-fold">
          <NumberRow row={autoFoldRow} value={shown.autoFoldSeconds} clamp={clampAutoFold} min={5} max={120}
            disabled={off} onSave={(autoFoldSeconds) => save({ autoFoldSeconds })} />
        </div>
      </div>
      <div className="pn-detail isl-settings-note" role="status">
        {error ?? (settingsAvailable ? '' : t('The island is available in the desktop app.'))}
      </div>
    </>
  )
}

export default { island: IslandSettings }
