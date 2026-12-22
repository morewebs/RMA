import { useState, useSyncExternalStore } from 'react'
import CompanionSlot from '../../companion/CompanionSlot.jsx'
import { companionEmote } from '../../companion/live.js'
import { hasLook, lookName, looks } from '../../companion/looks/library.js'
import { headerText, parseChoice, wornId } from '../../companion/looks/state.js'
import LooksGrid from '../../companion/LooksGrid.jsx'
import { setCompanionPrefs } from '../../companion/prefs.js'
import { useCompanionPrefs } from '../../companion/use-prefs.js'
import { t } from '../../i18n/index.js'
import Toggle from '../../Toggle.jsx'
import { rows } from './settings.js'
import '../../companion/looks.css'

const [looksRow, headersRow] = rows

let version = 0
const subscribeLooks = (fn) => looks.subscribe(() => { version++; fn() })
const looksVersion = () => version

function CompanionSettings() {
  const prefs = useCompanionPrefs()
  const [tried, setTried] = useState(null)
  const [refused, setRefused] = useState(false)
  useSyncExternalStore(subscribeLooks, looksVersion, looksVersion)
  const choice = parseChoice(prefs.look, hasLook)
  const id = wornId(tried ?? choice)

  const choose = (value) => {
    if (value === choice) return
    const kept = setCompanionPrefs({ look: value })
    setRefused(!kept)
    if (kept) companionEmote('look-chosen')
  }

  return (
    <div className="pn-list pn-list--tight">
      <div data-stg="companion-looks">
        <div className="pn-name">{t(looksRow.label)}</div>
        <div className="pn-detail">{t(looksRow.detail)}</div>
        <div className="lk-stage">
          {/* Beside the grid a look appears at once: only the island drops one in. */}
          <CompanionSlot size={120} look={id ? looks.find(id) : null} animateLook={false} />
          <div className="lk-header">{headerText({ hovered: tried, choice, nameOf: lookName })}</div>
        </div>
        <LooksGrid choice={choice} ids={looks.ids()} onTry={setTried} onChoose={choose} />
        <div className="pn-detail" role="status">{refused ? t('This browser would not keep the choice.') : null}</div>
      </div>
      <div className="pn-row" data-stg="companion-headers">
        <div>
          <div className="pn-name">{t(headersRow.label)}</div>
          <div className="pn-detail">{t(headersRow.detail)}</div>
        </div>
        <Toggle label={t(headersRow.label)} checked={prefs.headers} onChange={() => setRefused(!setCompanionPrefs({ headers: !prefs.headers }))} />
      </div>
    </div>
  )
}

export default {
  companion: CompanionSettings,
}
