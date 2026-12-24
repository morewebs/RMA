import { useState } from 'react'
import { formatDiagnosticsReport } from './diagnostics.js'
import { errorCopy } from './error-copy.js'

export default function DiagnosticsActions({ api, connection, sessionCount, appVersion }) {
  const [diagNote, setDiagNote] = useState(null)
  const [diagBusy, setDiagBusy] = useState(false)

  const collectReport = async () => {
    let daemon = null
    if (api?.diagnostics && connection?.state === 'connected') {
      try {
        daemon = await api.diagnostics()
      } catch {
        daemon = null
      }
    }
    return formatDiagnosticsReport({
      daemon,
      connection,
      sessionCount,
      appVersion,
      userAgent: typeof navigator !== 'undefined' ? navigator.userAgent : null,
    })
  }

  const copyDiagnostics = async () => {
    setDiagBusy(true)
    setDiagNote(null)
    try {
      const text = await collectReport()
      if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(text)
        setDiagNote('Copied redacted diagnostics to clipboard.')
      } else {
        setDiagNote('Clipboard is unavailable; use Download JSON instead.')
      }
    } catch (err) {
      setDiagNote(errorCopy(err))
    } finally {
      setDiagBusy(false)
    }
  }

  const downloadDiagnostics = async () => {
    setDiagBusy(true)
    setDiagNote(null)
    try {
      const text = await collectReport()
      const link = document.createElement('a')
      const stamp = new Date().toISOString().replace(/[:.]/g, '-').slice(0, 19)
      link.href = `data:application/json;charset=utf-8,${encodeURIComponent(text)}`
      link.download = `rma-diagnostics-${stamp}.json`
      document.body.appendChild(link)
      link.click()
      link.remove()
      setDiagNote('Saved redacted diagnostics bundle.')
    } catch (err) {
      setDiagNote(errorCopy(err))
    } finally {
      setDiagBusy(false)
    }
  }

  return (
    <div className="pn-row" data-stg="daemon-diagnostics">
      <div>
        <div className="pn-name">Support diagnostics</div>
        <div className="pn-detail">
          {diagNote ?? 'Redacted version, App status, and counts for bug reports (no tokens, keys, paths, or chats).'}
        </div>
      </div>
      <div className="pn-actions">
        <button type="button" className="pn-btn" onClick={copyDiagnostics} disabled={diagBusy}>
          Copy
        </button>
        <button type="button" className="pn-btn" onClick={downloadDiagnostics} disabled={diagBusy}>
          Download JSON
        </button>
      </div>
    </div>
  )
}

// A copy of the service's own record, beside it in the data folder.
export function BackupRow({ api, connection }) {
  const [backupNote, setBackupNote] = useState(null)
  const [backupBusy, setBackupBusy] = useState(false)

  const runBackup = async () => {
    if (!api?.backupState) return
    setBackupBusy(true)
    setBackupNote(null)
    try {
      await api.backupState()
      setBackupNote('Saved owner-only state.json.bak beside state.json.')
    } catch (err) {
      setBackupNote(errorCopy(err))
    } finally {
      setBackupBusy(false)
    }
  }

  if (connection?.state !== 'connected' || !api?.backupState) return null
  return (
    <div className="pn-row" data-stg="daemon-backup">
      <div>
        <div className="pn-name">State backup</div>
        <div className="pn-detail">
          {backupNote ?? 'Write an atomic owner-only backup copy of state.json in the data folder.'}
        </div>
      </div>
      <button type="button" className="pn-btn" onClick={runBackup} disabled={backupBusy}>
        {backupBusy ? 'Saving...' : 'Back up'}
      </button>
    </div>
  )
}
