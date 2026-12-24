// Settings > Models points at the Models tab of the Apps window, the one place
// where sources are connected and changed. The list here only says what the
// machine has, so a search for a source by name has somewhere to land.

import { useEffect, useState } from 'react'
import { createPortal } from 'react-dom'
import { CaretRight } from '@phosphor-icons/react'
import { useConsole } from './state/console.jsx'
import { isMobile } from './platform.js'
import HarnessManagerModal from './HarnessManagerModal.jsx'
import { connectionDetail, connectionSummary } from './models/connections.js'
import { connectionsProblem } from './models/connections-cache.js'

export default function SettingsModelsSection({ hidden, web = false, machineId = null, headerSlot = null }) {
  const { connectionsState, connectionsFor } = useConsole()
  const { connections, chatgptSharing, error } = connectionsState(machineId)
  // null, or how the window opens: { connect }.
  const [open, setOpen] = useState(null)
  const list = connections ?? []
  const here = !web && !isMobile

  // Read when the section is first looked at; the provider keeps the answer
  // and the failure, and this draws whichever there is.
  useEffect(() => {
    if (!hidden) connectionsFor(machineId).catch(() => {})
  }, [hidden, connectionsFor, machineId])

  return (
    <section
      className="stg-section"
      id="stg-models"
      aria-labelledby="stg-title-models"
      data-stg="models"
      hidden={hidden}
    >
      <header className="stg-head">
        <h2 className="stg-title" id="stg-title-models">Models</h2>
        <p className="stg-lead">
          Connect your own server once and pick its models in your Apps. A ChatGPT plan works in Codex.
        </p>
      </header>
      {headerSlot}
      <div className="pn-list pn-list--tight">
        {list.map((connection) => (
          <div className="pn-row" key={connection.id} data-stg={`connection-${connection.id}`}>
            <div>
              <div className="pn-name pv">{connection.name}</div>
              <div className="pn-detail"><span className="pv">{connectionDetail(connection)}</span> · {connectionSummary(connection, { chatgptSharing }).text}</div>
            </div>
          </div>
        ))}
        {list.length === 0 && (
          <div className="pn-row">
            <div role="status">
              <div className="pn-name">{connections ? 'No models connected' : error ? 'Models could not be loaded' : 'Loading models…'}</div>
              <div className="pn-detail">
                {error && !connections ? connectionsProblem(error) : 'Apps use their own models until you connect a source.'}
              </div>
            </div>
          </div>
        )}
      </div>
      <div className="pn-actions stg-models-actions">
        <button type="button" className="pn-btn" data-stg="models-manage" onClick={() => setOpen({ connect: false })}>
          Open Models <CaretRight size={12} aria-hidden="true" />
        </button>
        {here && (
          <button type="button" className="pn-btn" data-stg="models-connect" onClick={() => setOpen({ connect: true })}>
            Connect models
          </button>
        )}
      </div>
      {open && createPortal(
        <HarnessManagerModal
          initialTab="models"
          initialConnect={open.connect}
          initialDeviceId={web || isMobile ? machineId : null}
          web={web}
          stacked
          onClose={() => setOpen(null)}
        />,
        document.body,
      )}
    </section>
  )
}
