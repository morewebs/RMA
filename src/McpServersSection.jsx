// Settings > MCP servers: tools a session can call, set up by hand on a
// machine; a key never leaves it. (Plugins can ship MCP servers of their
// own - those live with their plugin, not here.)

import { PanelSkeleton } from './web/ConsoleSkeleton.jsx'
import { useRef, useState } from 'react'
import { Plus } from '@phosphor-icons/react'
import { createRemovalLock } from './removal-lock.js'
import AddMcpServerModal from './AddMcpServerModal.jsx'
import Toggle from './Toggle.jsx'
import { useConsole } from './state/console.jsx'
import { armRow, clearRow, rowIsArmed } from './row-confirm.js'
import { useArmedRow } from './use-armed-row.js'
import './devices.css'
import './panels.css'
import { errorCopy } from './error-copy.js'
import { projectName } from './projects.js'

// Derived, never stored: a server that is on still waits for its key.
const needsKey = (p) => p.enabled && p.needs_key && !p.has_key

function machineName(machines, id) {
  return (machines ?? []).find((m) => m.machine.id === id)?.machine.name ?? id
}

export default function McpServersSection() {
  const {
    machines,
    projects,
    mcpServers,
    mcpServersAnswered,
    removeMcpServer,
    setMcpServerEnabled,
    acknowledgeMcpServerKey,
  } = useConsole()
  const [adding, setAdding] = useState(false)
  const [error, setError] = useState(null)
  // The row is the only copy of the launch command and its binding, and a
  // chat that is running would keep starting a server the record no
  // longer describes: the first press arms, the second removes.
  const [armed, setArmed] = useState(null)
  // The row whose removal is in flight, so a second press cannot send a second
  // delete over the same row (the second would answer a 404).
  const [removing, setRemoving] = useState(null)
  // The lock the press mutates before React renders; `removing` is only what
  // the row draws. See src/removal-lock.js.
  const lockRef = useRef(null)
  // The arm ends when the row scrolls out of view or loses focus (see
  // use-armed-row.js), so a first press cannot outlive the user's attention.
  const armWatch = useArmedRow(armed, setArmed)
  const installed = mcpServers ?? []
  // One machine is the honest local state - the plural, the hostname, and
  // the install picker return by themselves when remote machines check in.
  const oneMachine = (machines ?? []).length <= 1

  const run = async (action, ...args) => {
    setError(null)
    setArmed(clearRow())
    try {
      await action(...args)
    } catch (err) {
      setError(errorCopy(err))
    }
  }

  const remove = async (id) => {
    // One claim per press: see src/removal-lock.js for why this cannot be the
    // `removing` state.
    if (!lockRef.current) lockRef.current = createRemovalLock()
    if (!lockRef.current.claim(id)) return
    setError(null)
    setArmed(clearRow())
    setRemoving(id)
    try {
      await removeMcpServer(id)
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      lockRef.current.release()
      setRemoving(null)
    }
  }

  return (
    <>
      <div className="pn-list pn-list--wide">
        {!installed.length && !mcpServersAnswered && (globalThis.window?.__OPENREMOTE_WEB__
          ? <PanelSkeleton label="Checking for MCP servers" />
          : <p className="pn-empty" role="status">Checking for MCP servers…</p>)}
        {installed.map((p) => {
          const waiting = needsKey(p)
          const host = machineName(machines, p.machine)
          const config = p.connection
          const project = projects?.find(item => item.id === config?.project)
          return (
            <div key={p.id} className="pn-row pn-row--stack" data-stg={`mcp-${p.id}`}>
              <div className="pn-row-main">
                <div>
                  {/* The person names these, so the name is theirs, not the
                      catalogue's: it blurs with their other content. */}
                  <div className="pn-name pv">{p.name}</div>
                  <div className="pn-detail">
                    {config && <>{config.transport === 'stdio' ? 'Local command' : config.transport.toUpperCase()} · {config.project ? (project ? projectName(project) : 'Unavailable project') : 'All projects'}{config.publish && ' · Git template'}{config.share && ' · Shared session'}{p.detail && ' · '}</>}
                    {p.detail}
                    {oneMachine ? '' : <> · <span className="pv">{host}</span></>}
                  </div>
                </div>
                <div className="pn-actions">
                  {waiting && (
                    <button type="button" className="pn-btn pn-btn--primary" onClick={() => run(() => acknowledgeMcpServerKey(p.id))}>
                      I&apos;ve set the key
                    </button>
                  )}
                  {rowIsArmed(armed, p.id) ? (
                    <button
                      type="button"
                      className="pn-btn pn-btn--danger"
                      ref={armWatch.buttonRef}
                      onBlur={armWatch.onBlur}
                      disabled={removing != null}
                      onClick={() => remove(p.id)}
                      title={config ? 'Remove this connection and its saved values from the machine' : 'Its launch command and binding go with it, and there is no undo'}
                    >
                      {removing === p.id ? "Removing…" : config ? "Remove connection and saved values" : "Remove it and its launch command"}
                    </button>
                  ) : (
                    <button
                      type="button"
                      className="pn-btn"
                      disabled={removing != null}
                      onClick={() => setArmed((curr) => armRow(curr, p.id))}
                    >
                      Remove
                    </button>
                  )}
                  <Toggle checked={p.enabled} onChange={() => run(() => setMcpServerEnabled(p.id, !p.enabled))} label={`Use ${p.name}`} />
                </div>
              </div>
              <code className="pn-command pv">{p.command}{config?.args.map(arg => ` ${/\s/.test(arg) ? JSON.stringify(arg) : arg}`)}</code>
              {config?.publish && <p className="pn-note">Removing this connection keeps the template in .openremote/mcp.</p>}
              {waiting && (
                <p className="pn-note">
                  Needs a key. Put it where the server reads it on {oneMachine ? 'this computer' : <span className="pv">{host}</span>}, then press I&apos;ve set the key.
                </p>
              )}
            </div>
          )
        })}
        <button type="button" className="stg-add-row" data-stg="mcp-add" onClick={() => setAdding(true)}>
          <Plus size={16} aria-hidden="true" />Add a server
        </button>
      </div>
      {error && <p className="pn-error">{error}</p>}
      {adding && <AddMcpServerModal onClose={() => setAdding(false)} />}
    </>
  )
}
