import { useState } from 'react'
import { INTEGRATION_LEVELS, integrationLevelOf } from './integration-mode.js'
import { SettingsFold } from './settings-controls.jsx'
import { errorCopy } from './error-copy.js'

export default function IntegrationModeSection({ capabilities, setIntegrationMode }) {
  const current = integrationLevelOf(capabilities)
  const [pending, setPending] = useState(null)
  const [error, setError] = useState(null)

  const choose = async (next) => {
    if (pending || next === current) return
    setPending(next)
    setError(null)
    try {
      await setIntegrationMode(next)
    } catch (err) {
      setError(errorCopy(err) || 'Could not update integration mode. Try again.')
    } finally {
      setPending(null)
    }
  }

  return (
    <>
      <div className="pn-list pn-list--tight">
        <div role="radiogroup" aria-label="RMA integration mode">
          {INTEGRATION_LEVELS.map((level) => (
            <label key={level.id} className="stg-int-row">
              <input type="radio" name="integration-mode" checked={(pending ?? current) === level.id}
                disabled={!!pending} onChange={() => choose(level.id)} />
              <span>
                <span className="pn-name">{level.label}</span>
                <span className="pn-detail">{level.summary}</span>
              </span>
              <span className="stg-int-tag" role="status">
                {pending === level.id ? 'Saving…' : level.badge}
              </span>
            </label>
          ))}
        </div>
        <SettingsFold title="Compare the modes" detail="What each one includes.">
          <div className="stg-int-more">
            {INTEGRATION_LEVELS.map((level) => (
              <div key={level.id}>
                <div className="pn-name">{level.label}</div>
                <ul>{level.highlights.map((item) => <li key={item}>{item}</li>)}</ul>
              </div>
            ))}
          </div>
        </SettingsFold>
      </div>
      {error && <p className="pn-detail stg-int-error" role="alert">{error}</p>}
    </>
  )
}
