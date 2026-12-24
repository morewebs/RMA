import { useEffect, useRef, useState } from 'react'
import { ArrowRight, LockKey, Plugs, Plus, X } from '@phosphor-icons/react'
import { useDialog } from '../dialog-focus.js'
import { useBack } from '../use-back.js'
import { useConsole } from '../state/console.jsx'
import { accountFetch } from './account-session.js'
import { machinesOf } from './devices.js'
import { endpointUrl, endpointView } from './workspace-settings.js'

const permissions = [
  ['machines:read', 'See devices'], ['chats:read', 'Read chats'], ['chats:prompt', 'Send messages'],
  ['chats:create', 'Start chats'], ['chats:control', 'Control running chats'], ['approvals:answer', 'Answer approvals'],
]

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
const endpointList = payload => {
  if (!Array.isArray(payload?.endpoints)) throw new Error('The account returned an incomplete endpoint list.')
  return payload.endpoints
}

export function useAccountSettings(gateway, section, visible) {
  const [feedback, setFeedback] = useState(null)
  const [busy, setBusy] = useState(false)
  const locked = useRef(false)
  // Don't let a read that started before a write overwrite its confirmed state.
  const readable = visible && !busy
  const integrations = readable && section === 'workspace-integrations'
  const prefs = useAccountRead(gateway, '/prefs', integrations || (readable && ['workspace-general', 'workspace-security'].includes(section)), prefsResponse)
  const endpoints = useAccountRead(gateway, '/mcp/endpoints', integrations, endpointList)

  async function write(path, method, body, success, done) {
    if (locked.current) return
    locked.current = true
    setBusy(true)
    setFeedback(null)
    try {
      const payload = await json(gateway, path, { method, body })
      if (path === '/prefs') {
        const next = prefsResponse(payload)
        prefs.setValue(next)
        if (next.privacy_mode === 'e2ee') endpoints.setValue(rows => rows?.map(row => ({ ...row, enabled: false })) ?? null)
      } else {
        if (method === 'DELETE') endpoints.setValue(rows => rows?.filter(row => encodeURIComponent(row.id) !== path.split('/').at(-1)) ?? null)
        endpoints.reload()
      }
      setFeedback({ text: success })
      done?.()
    } catch (error) {
      return error.message
    } finally {
      locked.current = false
      setBusy(false)
    }
  }
  return {
    prefs: prefs.value, prefsError: prefs.error, reloadPrefs: prefs.reload,
    endpoints: endpoints.value, endpointsError: endpoints.error, reloadEndpoints: endpoints.reload,
    feedback, busy, write, clearFeedback: () => setFeedback(null),
    report: (text, error = false) => setFeedback({ text, error }),
  }
}

function SettingsDialog({ title, detail, onClose, busy, children }) {
  const panel = useRef(null)
  const close = () => { if (!busy) onClose() }
  useBack(true, close)
  useDialog(panel, close)
  return <div className="dv-modal-backdrop" onMouseDown={event => { if (event.target === event.currentTarget) close() }}>
    <div className="dv-modal wst-dialog" role="dialog" aria-modal="true" aria-label={title} tabIndex={-1} ref={panel}>
      <div className="dv-modal-head"><h2 className="dv-modal-title">{title}</h2>
        <button type="button" className="wst-icon-button" aria-label="Close" onClick={close} disabled={busy}><X size={18} aria-hidden="true" /></button></div>
      {detail && <p className="wst-dialog-detail">{detail}</p>}
      {children}
    </div>
  </div>
}

function Confirm({ title, detail, label, danger, busy, onCancel, onConfirm }) {
  const [error, setError] = useState(null)
  return <SettingsDialog title={title} detail={detail} onClose={onCancel} busy={busy}>
    {error && <p className="wst-form-error" role="alert">{error}</p>}
    <div className="wst-actions wst-dialog-actions">
      <button type="button" className="wst-button" disabled={busy} onClick={onCancel}>Cancel</button>
      <button type="button" className={'wst-button ' + (danger ? 'wst-danger' : 'wst-primary')} disabled={busy} onClick={async () => {
        setError(null)
        const result = await onConfirm()
        if (result) setError(result)
      }}>{busy ? 'Saving…' : label}</button>
    </div>
  </SettingsDialog>
}

function EndpointEditor({ endpoint, devices, busy, onSave, onCancel }) {
  const [selected, setSelected] = useState(() => new Set(endpoint?.machine_ids ?? []))
  const [mode, setMode] = useState(endpoint?.machine_scope ?? 'selected')
  const [error, setError] = useState(null)
  return <SettingsDialog title={endpoint ? 'Edit endpoint' : 'New endpoint'} detail="Choose which machines and actions this client can access." onClose={onCancel} busy={busy}>
    <form className="wst-endpoint-form" onSubmit={async (event) => {
      event.preventDefault()
      const form = new FormData(event.currentTarget)
      const scopes = form.getAll('permission')
      if (!scopes.length) { setError('Choose at least one permission.'); return }
      setError(null)
      const result = await onSave({ name: form.get('name'), client_hint: form.get('client'), machine_scope: mode,
        machine_ids: mode === 'all' ? [] : [...selected], scopes, instructions: form.get('instructions') })
      if (result) setError(result)
    }}>
      <label>Name <input name="name" required maxLength={64} defaultValue={endpoint?.name} /></label>
      <label>Client <select name="client" defaultValue={endpoint?.client_hint ?? 'custom'}><option value="custom">Any MCP client</option><option value="claude">Claude</option><option value="gemini">Gemini</option></select></label>
      <label>Devices <select value={mode} onChange={event => setMode(event.currentTarget.value)}><option value="selected">Selected devices</option><option value="all">All devices</option></select></label>
      {mode === 'selected' && <fieldset><legend>Allowed devices</legend>
        {devices.length ? devices.map(device => <label key={device.id}><input type="checkbox" checked={selected.has(device.id)} onChange={event => {
          const checked = event.currentTarget.checked
          setSelected(current => { const next = new Set(current); if (checked) next.add(device.id); else next.delete(device.id); return next })
        }} /><span className="pv">{device.name}</span></label>) : <p>Link a machine first.</p>}
      </fieldset>}
      <fieldset><legend>Permissions</legend>{permissions.map(([id, label]) => <label key={id}>
        <input name="permission" type="checkbox" value={id} defaultChecked={endpoint ? endpoint.scopes?.includes(id) : id === 'machines:read'} />{label}
      </label>)}</fieldset>
      <label>Instructions <textarea name="instructions" maxLength={1000} defaultValue={endpoint?.instructions} /></label>
      {error && <p className="wst-form-error" role="alert">{error}</p>}
      <div className="wst-actions wst-dialog-actions">
        <button type="button" className="wst-button" disabled={busy} onClick={onCancel}>Cancel</button>
        <button type="submit" className="wst-button wst-primary" disabled={busy || (mode === 'selected' && !selected.size)}>{busy ? 'Saving…' : 'Save endpoint'}</button>
      </div>
    </form>
  </SettingsDialog>
}

function ReadError({ message, retry }) {
  return message ? <div className="wst-feedback" role="alert"><span>{message}</span><button type="button" className="wst-button" onClick={retry}>Try again</button></div> : null
}

export function WorkspacePrivacy({ settings, openMcp }) {
  const { prefs, prefsError, reloadPrefs, write, busy } = settings
  const [confirm, setConfirm] = useState(null)
  const enabled = prefs?.privacy_mode === 'cloud_features'
  return <>
    <div className="wst-section-bar"><h3>Connection mode</h3></div>
    <div className="wst-list">
      <div className="wst-row wst-row-icon">
        <span className="wst-icon-box">{enabled ? <Plugs size={20} aria-hidden="true" /> : <LockKey size={20} aria-hidden="true" />}</span>
        <div><h4>{prefs ? enabled ? 'Cloud features enabled' : 'End-to-end encrypted' : 'Connection mode'}</h4>
          <p>{prefs ? enabled ? 'Live requests to your hosted endpoints pass through Moreweb.' : 'Hosted endpoints are off.' : prefsError ? 'Could not check the current mode.' : 'Checking your account…'}</p></div>
        {prefs && <button type="button" className="wst-button" disabled={busy} onClick={() => setConfirm({ enable: !enabled })}>{enabled ? 'Turn off Cloud features' : 'Enable Cloud features'}</button>}
      </div>
    </div>
    <ReadError message={prefsError} retry={reloadPrefs} />
    <section className="wst-section"><div className="wst-section-bar"><h3>Hosted access</h3></div>
      <div className="wst-list"><div className="wst-row"><div><h4>Cloud MCP</h4><p>See which clients can connect to your machines and what each one can do.</p></div>
        <button type="button" className="wst-button" onClick={openMcp}>View endpoints <ArrowRight size={14} aria-hidden="true" /></button>
      </div></div>
    </section>
    {confirm && <Confirm title={confirm.enable ? 'Enable Cloud features?' : 'Turn off Cloud features?'}
      detail={confirm.enable ? 'Live requests to hosted endpoints will pass through Moreweb. You choose which machines and actions each endpoint can access. Machine MCP is turned on separately, on each computer.' : 'All your hosted endpoints will be paused.'}
      label={confirm.enable ? 'Enable Cloud features' : 'Turn off Cloud features'} busy={busy} onCancel={() => setConfirm(null)}
      onConfirm={() => write('/prefs', 'PUT', { privacy_mode: confirm.enable ? 'cloud_features' : 'e2ee' }, 'Connection mode saved.', () => setConfirm(null))} />}
  </>
}

export function WorkspaceMcp({ settings, gateway, openPrivacy }) {
  const { devices } = useConsole()
  const { prefs, prefsError, reloadPrefs, endpoints, endpointsError, reloadEndpoints, write, busy, report } = settings
  const [editor, setEditor] = useState(null)
  const [deleting, setDeleting] = useState(null)
  const enabled = prefs?.privacy_mode === 'cloud_features'
  const changeEndpoint = async (path, body, success) => {
    const error = await write(path, 'PATCH', body, success)
    if (error) report(error, true)
  }
  return <>
    <div className="wst-section-bar"><div><h3>Endpoints</h3><p>Connect an MCP client to your machines with only the permissions you choose. Links from Machine MCP are listed here too.</p></div>
      {enabled && <button type="button" className="wst-button wst-primary" disabled={busy} aria-haspopup="dialog" onClick={() => setEditor({ endpoint: null })}><Plus size={16} aria-hidden="true" /> New endpoint</button>}
    </div>
    <ReadError message={prefsError} retry={reloadPrefs} />
    <ReadError message={endpointsError} retry={reloadEndpoints} />
    {prefs && !enabled && <div className="wst-empty wst-mcp-empty"><span className="wst-icon-box"><LockKey size={22} aria-hidden="true" /></span>
      <div><strong>Hosted endpoints are off</strong><p>Enable Cloud features in Privacy &amp; access to connect an MCP client.</p></div>
      <button type="button" className="wst-button" onClick={openPrivacy}>Privacy &amp; access</button></div>}
    {endpoints === null && !endpointsError && <div className="wst-empty" role="status">Loading endpoints…</div>}
    {enabled && endpoints?.length === 0 && <div className="wst-empty"><span className="wst-icon-box"><Plugs size={22} aria-hidden="true" /></span>
      <div><strong>No endpoints yet</strong><p>Create an endpoint to give an MCP client access to your RMA machines.</p></div></div>}
    {endpoints?.length > 0 && <div className="wst-list">{endpoints.map(endpoint => {
      const path = '/mcp/endpoints/' + encodeURIComponent(endpoint.id)
      const view = endpointView(endpoint, devices)
      const noun = view.machine ? 'Link' : 'Endpoint'
      return <div className="wst-row wst-endpoint-row" key={endpoint.id}>
        <div><h4 className="pv">{view.name}</h4><p>{view.detail}</p></div>
        <div className="wst-actions">
          <button type="button" className="wst-button" onClick={async () => {
            try { await navigator.clipboard.writeText(endpointUrl(gateway.api, endpoint)); report(view.machine ? 'Link copied.' : 'Endpoint URL copied.') }
            catch { report(view.machine ? 'Could not copy the link.' : 'Could not copy the endpoint URL.', true) }
          }}>{view.machine ? 'Copy link' : 'Copy URL'}</button>
          {enabled && <>
            {!view.machine && <button type="button" className="wst-button" disabled={busy} onClick={() => setEditor({ endpoint })}>Edit</button>}
            <button type="button" className="wst-button" disabled={busy} onClick={() => void changeEndpoint(path, { enabled: !endpoint.enabled }, `${noun} ${endpoint.enabled ? 'paused' : 'enabled'}.`)}>{endpoint.enabled ? 'Pause' : 'Enable'}</button>
          </>}
          <button type="button" className="wst-button wst-danger-text" disabled={busy} onClick={() => setDeleting({ path, name: view.name, machine: view.machine })}>Delete</button>
        </div>
      </div>
    })}</div>}
    {editor && <EndpointEditor endpoint={editor.endpoint} devices={machinesOf({ devices })} busy={busy} onCancel={() => setEditor(null)} onSave={body => {
      const id = editor.endpoint?.id
      return write(id ? '/mcp/endpoints/' + encodeURIComponent(id) : '/mcp/endpoints', id ? 'PATCH' : 'POST', body, 'Endpoint saved.', () => setEditor(null))
    }} />}
    {deleting && <Confirm title={deleting.machine ? 'Delete this link?' : 'Delete endpoint?'}
      detail={deleting.machine
        ? <>Assistants will no longer be able to work on <strong className="pv">{deleting.name}</strong>. You can make a new link there, in Settings, Machine MCP.</>
        : <>Clients using <strong className="pv">{deleting.name}</strong> will no longer be able to connect.</>}
      label={deleting.machine ? 'Delete link' : 'Delete endpoint'} danger busy={busy} onCancel={() => setDeleting(null)}
      onConfirm={() => write(deleting.path, 'DELETE', null, deleting.machine ? 'Link deleted.' : 'Endpoint deleted.', () => setDeleting(null))} />}
  </>
}
