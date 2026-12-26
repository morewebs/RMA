import { useEffect, useRef, useState } from 'react'
import { ArrowSquareOut } from '@phosphor-icons/react'
import { accountFetch } from './account-session.js'
import { dashboardUrl } from './workspace-settings.js'

async function json(target, path, { signal = AbortSignal.timeout(15000), ...options } = {}) {
  const response = await accountFetch(target, path, { ...options, signal })
  if (response.status === 204) return null
  const payload = await response.json().catch(() => null)
  if (!response.ok) throw new Error(payload?.message || payload?.error || 'RMA settings could not be reached.')
  return payload
}

function useAccountRead(gateway, path, enabled, decode) {
  const [value, setValue] = useState(null)
  const [error, setError] = useState(null)
  const [revision, setRevision] = useState(0)
  const reload = () => { setError(null); setRevision(current => current + 1) }
  useEffect(() => {
    if (!enabled) return undefined
    const controller = new AbortController()
    const signal = AbortSignal.any([controller.signal, AbortSignal.timeout(15000)])
    void json(gateway, path, { signal }).then(payload => {
      if (!controller.signal.aborted) { setError(null); setValue(decode(payload)) }
    }).catch(problem => {
      if (!controller.signal.aborted) setError(problem.message)
    })
    return () => controller.abort()
  }, [gateway, path, enabled, revision, decode])
  return { value, setValue, error, reload }
}

const prefsResponse = payload => {
  if (typeof payload?.auto_update !== 'boolean' || !['e2ee', 'cloud_features'].includes(payload.privacy_mode)) {
    throw new Error('The account returned incomplete preferences.')
  }
  return payload
}
export function useAccountSettings(gateway, section, visible) {
  const [feedback, setFeedback] = useState(null)
  const [busy, setBusy] = useState(false)
  const locked = useRef(false)
  // Don't let a read that started before a write overwrite its confirmed state.
  const prefs = useAccountRead(gateway, '/prefs', visible && !busy && section === 'workspace-general', prefsResponse)

  async function writePrefs(body, success) {
    if (locked.current) return
    locked.current = true
    setBusy(true)
    setFeedback(null)
    try {
      prefs.setValue(prefsResponse(await json(gateway, '/prefs', { method: 'PUT', body })))
      setFeedback({ text: success })
    } catch (error) {
      return error.message
    } finally {
      locked.current = false
      setBusy(false)
    }
  }
  return {
    prefs: prefs.value, prefsError: prefs.error, reloadPrefs: prefs.reload,
    feedback, busy, writePrefs, clearFeedback: () => setFeedback(null),
    report: (text, error = false) => setFeedback({ text, error }),
  }
}

/** Security and Cloud MCP belong to the account, so they live on its dashboard. */
const dashboardPages = {
  'workspace-security': ['Connection mode', 'Choose end-to-end encryption or Cloud features, and check your device keys.'],
  'workspace-integrations': ['Endpoints and links', 'Create, edit, pause or delete Cloud MCP endpoints and the links to your computers.'],
}

export function DashboardPage({ section }) {
  const [title, detail] = dashboardPages[section]
  return <div className="wst-list">
    <div className="wst-row">
      <div><h4>{title}</h4><p>{detail}</p></div>
      <a className="wst-button" href={dashboardUrl(section)} target="_blank" rel="noreferrer">Open dashboard <ArrowSquareOut size={14} aria-hidden="true" /></a>
    </div>
  </div>
}
