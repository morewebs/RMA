import { useState } from 'react'
import { setCompanionPrefs } from '../../companion/prefs.js'
import { useCompanionPrefs } from '../../companion/use-prefs.js'
import { t } from '../../i18n/index.js'
import Toggle from '../../Toggle.jsx'
import { rows } from './settings.js'

const [enabledRow, doorRow, nightRow] = rows

// The Studio's switches, drawn in Settings and under the scene.
export default function StudioSwitches() {
  const prefs = useCompanionPrefs()
  const [refused, setRefused] = useState(false)
  const set = (partial) => setRefused(!setCompanionPrefs(partial))
  const name = (row) => (
    <div>
      <div className="pn-name">{t(row.label)}</div>
      <div className="pn-detail">{t(row.detail)}</div>
    </div>
  )
  const toggle = (row, key) => <Toggle label={t(row.label)} checked={prefs[key]} onChange={() => set({ [key]: !prefs[key] })} />
  return (
    <div className="pn-list pn-list--tight">
      <div className="pn-row" data-stg="studio-enabled">{name(enabledRow)}{toggle(enabledRow, 'studio')}</div>
      <div className="pn-row" data-stg="studio-door">{name(doorRow)}{toggle(doorRow, 'door')}</div>
      <div className="pn-row" data-stg="studio-day-night">{name(nightRow)}{toggle(nightRow, 'dayNight')}</div>
      <div className="pn-detail" role="status">{refused ? t('This browser would not keep the choice.') : null}</div>
    </div>
  )
}
