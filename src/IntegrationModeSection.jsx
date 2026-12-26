import { useState } from 'react'
import { isDirectMode } from './integration-mode.js'
import Toggle from './Toggle.jsx'
import { errorCopy } from './error-copy.js'

/** The switch that runs Apps as they come, for the computer this console is on. */
export default function IntegrationModeSection({ capabilities, setIntegrationMode }) {
  const direct = isDirectMode(capabilities)
  const [pending, setPending] = useState(false)
  const [error, setError] = useState(null)

  const change = async () => {
    setPending(true)
    setError(null)
    try {
      await setIntegrationMode(direct ? 'standard' : 'direct')
    } catch (err) {
      setError(errorCopy(err) || 'That could not be changed. Try again.')
    } finally {
      setPending(false)
    }
  }

  return (
    <div className="pn-list pn-list--tight">
      <div className="pn-row" data-stg="integration-mode-selector">
        <div>
          <div className="pn-name">Use Apps without RMA’s tools</div>
          <div className="pn-detail">
            Turns off worker chats, plugins, MCP servers, browser tools and switching Apps in a chat, and hides
            Board, Bots, Automations and Skills. Nothing you set up is lost.
          </div>
          {error && <div className="pn-error" role="alert">{error}</div>}
        </div>
        <Toggle checked={direct} onChange={change} pending={pending} disabled={!capabilities} label="Use Apps without RMA’s tools" />
      </div>
    </div>
  )
}
