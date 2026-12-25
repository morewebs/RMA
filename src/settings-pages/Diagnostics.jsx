import { useEffect, useState } from 'react'
import { version } from '../../package.json'
import DiagnosticsActions, { BackupRow } from '../DiagnosticsActions.jsx'
import { hasTauri } from '../pick-folder.js'
import { isMobile } from '../platform.js'
import { SettingsFold } from '../settings-controls.jsx'
import { useConsole } from '../state/console.jsx'
import Page from './Page.jsx'
import { useEachVisit, useFocusTick, usePageReport, useShell } from './shell.js'

export default function Diagnostics({ onManualConnect }) {
  const { web } = useShell()
  const { api, connection, sessions, disconnect } = useConsole()
  const focusTick = useFocusTick()
  const [confirmDisconnect, setConfirmDisconnect] = useState(false)
  useEachVisit(() => setConfirmDisconnect(false))

  // The shell restart: this side is a single invoke; the console heals
  const [restarting, setRestarting] = useState(false)
  const restartDaemon = async () => {
    if (!hasTauri || restarting) return
    setRestarting(true)
    try {
      const { invoke } = await import('@tauri-apps/api/core')
      await invoke('daemon_restart')
    } catch {
      /* the poll reports the outcome either way */
    }
    setTimeout(() => setRestarting(false), 4000)
  }

  // The daemon's port and data dir, straight from the shell's own
  // record of the sidecar. Browser dev has no sidecar - no dead rows. Asked
  // again on a reconnect and on focus: a restart can move the port while the
  // window is in the background.
  const [daemonDetail, setDaemonDetail] = useState(null)
  useEffect(() => {
    if (!hasTauri) return
    let cancelled = false
    const ask = async () => {
      try {
        const { invoke } = await import('@tauri-apps/api/core')
        const info = await invoke('daemon_info')
        if (!cancelled && info?.url) setDaemonDetail(info)
      } catch {
        /* the row simply stays absent */
      }
    }
    ask()
    return () => {
      cancelled = true
    }
  }, [connection.state, focusTick])

  usePageReport('diagnostics', {
    absent: [
      !daemonDetail?.url && 'daemon-address',
      !hasTauri && 'daemon-restart',
      // The connect row is drawn only while nothing is connected, and only
      // where the console can offer the form.
      (!onManualConnect || connection.state === 'connected') && 'daemon-connect',
    ],
  })

  return (
    <Page
      id="diagnostics"
      title="Diagnostics"
      lead={web || isMobile
        ? 'Check the connection and inspect diagnostics for the selected machine.'
        : 'The background service that runs chats on this computer.'}
      machine
    >
      <div className="pn-list pn-list--tight">
        <div className="pn-row" data-stg="daemon-connection">
          <div>
            <div className="pn-name">{connection.state === 'connected' ? 'Connected' : 'Not connected'}</div>
            <div className="pn-detail">
              {connection.state === 'connected'
                ? confirmDisconnect
                  ? 'The saved address and token are forgotten; your chats, plugins and settings stay.'
                  : web
                    ? "Connected to the selected machine over your encrypted Cloud link."
                    : isMobile
                      ? "Connected to RMA's background service."
                      : "Connected to RMA's background service on this computer."
                : connection.error ?? 'Start the app, or use Connect by address below.'}
            </div>
          </div>
          {!web && !isMobile ? (
            confirmDisconnect ? (
              <div className="pn-actions">
                <button type="button" className="pn-btn" onClick={() => setConfirmDisconnect(false)}>Cancel</button>
                <button type="button" className="pn-btn" onClick={disconnect}>Forget</button>
              </div>
            ) : connection.state === 'connected' ? (
              <button
                type="button"
                className="pn-btn"
                onClick={() => setConfirmDisconnect(true)}
              >
                Forget
              </button>
            ) : null
          ) : null}
        </div>
        {!web && !isMobile && onManualConnect && connection.state !== 'connected' && (
          <div className="pn-row" data-stg="daemon-connect">
            <div>
              <div className="pn-name">Connect by address</div>
              <div className="pn-detail">Connect to an RMA service you run yourself, by its address and access key.</div>
            </div>
            <button type="button" className="pn-btn" onClick={onManualConnect}>
              Connect
            </button>
          </div>
        )}
        {hasTauri && !web && !isMobile && (
          <div className="pn-row" data-stg="daemon-restart">
            <div>
              <div className="pn-name">Restart the background service</div>
              <div className="pn-detail">
                {restarting
                  ? 'The background service is coming back; this window reconnects on its own.'
                  : 'Stops running chats (stopped ones can resume) and starts the service again.'}
              </div>
            </div>
            <button
              type="button"
              className="pn-btn"
              onClick={restartDaemon}
              disabled={restarting}
            >
              {restarting ? 'Restarting' : 'Restart'}
            </button>
          </div>
        )}
        <DiagnosticsActions
          api={api}
          connection={connection}
          sessionCount={(sessions ?? []).length}
          appVersion={version}
        />
        <SettingsFold title="Service details" detail="Chats on record, its address, and a backup.">
        <div className="pn-row" data-stg="daemon-chats">
          <div>
            <div className="pn-name">{(sessions ?? []).length} {(sessions ?? []).length === 1 ? 'chat' : 'chats'} on record</div>
            <div className="pn-detail">Chats survive a restart of the background service; stopped ones can resume.</div>
          </div>
        </div>
        {!web && !isMobile && daemonDetail?.url && (
          <div className="pn-row" data-stg="daemon-address">
            <div>
              <div className="pn-name">{daemonDetail.url.replace(/^https?:\/\//, '')}</div>
              <div className="pn-detail">
                {daemonDetail.data_dir ? <span className="pv">{daemonDetail.data_dir}</span> : 'The local address the console talks to.'}
              </div>
            </div>
          </div>
        )}
        <BackupRow api={api} connection={connection} />
        </SettingsFold>
      </div>
    </Page>
  )
}
