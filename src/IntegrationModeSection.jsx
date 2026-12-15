import { useState } from 'react'
import { INTEGRATION_LEVELS, integrationLevelOf } from './integration-mode.js'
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
    <div className="stg-int-mode">
      <p className="stg-int-intro">
        Choose how much RMA layers on top of your coding Apps. Switching modes keeps your installed
        plugins, bots, and chats intact.
      </p>
      <div className="stg-int-grid" role="radiogroup" aria-label="RMA integration mode">
        {INTEGRATION_LEVELS.map((level) => {
          const selected = current === level.id
          const busy = pending === level.id
          return (
            <button
              key={level.id}
              type="button"
              role="radio"
              aria-checked={selected}
              disabled={!!pending}
              className={`stg-int-card${selected ? ' is-selected' : ''}${level.id === 'ultra' ? ' is-ultra' : ''}`}
              onClick={() => choose(level.id)}
            >
              <div className="stg-int-card-head">
                <span className="stg-int-card-name">{level.label}</span>
                {level.badge && <span className="stg-int-badge">{level.badge}</span>}
                {busy && <span className="stg-int-status">Saving...</span>}
              </div>
              <div className="stg-int-tagline">{level.tagline}</div>
              <p className="stg-int-summary">{level.summary}</p>
              <ul className="stg-int-list">
                {level.highlights.map((item) => (
                  <li key={item}>{item}</li>
                ))}
              </ul>
            </button>
          )
        })}
      </div>
      {error && (
        <p className="pn-detail stg-int-error" role="alert">
          {error}
        </p>
      )}
    </div>
  )
}
