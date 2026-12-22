import { useEffect, useRef, useState } from 'react'
import MachinesView from '../MachinesView.jsx'
import AppearanceSetting from '../AppearanceSetting.jsx'
import { applyAppearance, loadPrefs, savePrefs } from '../settings.js'
import { useConsole } from '../state/console.jsx'
import { accountFetch } from './account-session.js'
import { machinesOf } from './devices.js'

const permissions = [
  ['machines:read', 'See devices'], ['chats:read', 'Read chats'], ['chats:prompt', 'Send messages'],
  ['chats:create', 'Start chats'], ['chats:control', 'Control running chats'], ['approvals:answer', 'Answer approvals'],
]
const sections = [['general', 'General'], ['devices', 'Devices'], ['security', 'Security & integrations'], ['machine', 'Workspace preferences']]

async function json(target, path, options) {
  const response = await accountFetch(target, path, { signal: AbortSignal.timeout(15000), ...options })
  if (response.status === 204) return null
  const payload = await response.json().catch(() => null)
  if (!response.ok) throw new Error(payload?.message || payload?.error || 'RMA settings could not be reached.')
  return payload
}

function EndpointEditor({ endpoint, devices, busy, onSave, onCancel }) {
  const [selected, setSelected] = useState(() => new Set(endpoint?.machine_ids ?? []))
  const [mode, setMode] = useState(endpoint?.machine_scope ?? 'selected')
  return <form className="rma-endpoint-editor" onSubmit={(event) => {
    event.preventDefault()
    const form = new FormData(event.currentTarget)
    onSave({ name: form.get('name'), client_hint: form.get('client'), machine_scope: mode,
      machine_ids: mode === 'all' ? [] : [...selected], scopes: form.getAll('permission'), instructions: form.get('instructions') })
  }}>
    <h3>{endpoint ? 'Edit endpoint' : 'New endpoint'}</h3>
    <label>Name <input name="name" required maxLength={64} defaultValue={endpoint?.name} /></label>
    <label>Client <select name="client" defaultValue={endpoint?.client_hint ?? 'custom'}><option value="custom">Any MCP client</option><option value="claude">Claude</option><option value="gemini">Gemini</option></select></label>
    <label>Devices <select value={mode} onChange={(event) => setMode(event.currentTarget.value)}><option value="selected">Selected devices</option><option value="all">All devices</option></select></label>
    {mode === 'selected' && <fieldset><legend>Allowed devices</legend>
      {devices.length ? devices.map((device) => <label key={device.id} className="pv"><input type="checkbox" checked={selected.has(device.id)} onChange={(event) => {
        const next = new Set(selected)
        if (event.currentTarget.checked) next.add(device.id); else next.delete(device.id)
        setSelected(next)
      }} />{device.name}</label>) : <p>Link a device first.</p>}
    </fieldset>}
    <fieldset><legend>Permissions</legend>{permissions.map(([id, label]) => <label key={id}>
      <input name="permission" type="checkbox" value={id} defaultChecked={endpoint ? endpoint.scopes.includes(id) : id === 'machines:read'} />{label}
    </label>)}</fieldset>
    <label>Instructions <textarea name="instructions" maxLength={1000} defaultValue={endpoint?.instructions} /></label>
    <div className="rma-setting-actions"><button type="submit" disabled={busy || (mode === 'selected' && !selected.size)}>Save endpoint</button><button type="button" onClick={onCancel}>Cancel</button></div>
  </form>
}

export default function WorkspaceSettings({ target, gateway, activeMachineId, onPickMachine, openDevice, machineSettings }) {
  const sectionFor = (section) => section === 'workspace-integrations' ? 'security' : section?.slice('workspace-'.length) ?? 'general'
  const [section, setSection] = useState(() => sectionFor(target?.section))
  const { devices, cloud, signOutCloud } = useConsole()
  const [prefs, setPrefs] = useState(null)
  const [endpoints, setEndpoints] = useState(null)
  const [problem, setProblem] = useState(null)
  const [notice, setNotice] = useState(null)
  const [appearance, setAppearance] = useState(() => loadPrefs().appearance)
  const [retry, setRetry] = useState(0)
  const [busy, setBusy] = useState(false)
  const [editor, setEditor] = useState(null)
  const [confirmation, setConfirmation] = useState(null)
  const locked = useRef(false)
  const needsPrefs = section === 'general' || section === 'security'
  const needsEndpoints = section === 'security'
  useEffect(() => { setSection(sectionFor(target?.section)) }, [target?.section])
  useEffect(() => {
    const controller = new AbortController()
    const options = { signal: AbortSignal.any([controller.signal, AbortSignal.timeout(15000)]) }
    const reads = []
    if (needsPrefs) reads.push(json(gateway, '/prefs', options).then((data) => { if (!controller.signal.aborted) setPrefs(data) }))
    if (needsEndpoints) reads.push(json(gateway, '/mcp/endpoints', options).then((data) => { if (!controller.signal.aborted) setEndpoints(data?.endpoints ?? []) }))
    void Promise.all(reads).catch((error) => { if (!controller.signal.aborted) setProblem(error.message) })
    return () => controller.abort()
  }, [gateway, needsPrefs, needsEndpoints, retry])

  async function write(path, method, body, message, done) {
    if (locked.current) return
    locked.current = true
    setBusy(true)
    setProblem(null)
    setNotice(null)
    try {
      const result = await json(gateway, path, { method, body })
      if (path === '/prefs') setPrefs(result)
      if (needsEndpoints) {
        if (method === 'DELETE') setEndpoints((current) => current?.filter((row) => row.id !== path.split('/').at(-1)))
        else if (path === '/prefs' && result?.privacy_mode === 'e2ee') setEndpoints((current) => current?.map((row) => ({ ...row, enabled: false })))
      }
      setRetry((current) => current + 1)
      setNotice(message)
      done?.()
    } catch (error) { setProblem(error.message) }
    finally { locked.current = false; setBusy(false) }
  }
  return <div className="rma-settings">
    <h1>Settings</h1>
    <nav className="rma-setting-tabs" aria-label="Settings sections">{sections.map(([id, label]) =>
      <button type="button" key={id} aria-current={section === id ? 'page' : undefined} onClick={() => {
        if (id === 'general') setAppearance(loadPrefs().appearance)
        setSection(id); setProblem(null); setNotice(null); setConfirmation(null); setEditor(null)
      }}>{label}</button>)}</nav>
    {problem && <p role="alert">{problem} <button type="button" onClick={() => { setProblem(null); setRetry((current) => current + 1) }}>Reload settings</button></p>}
    {notice && <p role="status">{notice}</p>}
    {section === 'devices' && <MachinesView web embedded activeMachineId={activeMachineId} onPickMachine={onPickMachine} openDevice={openDevice} />}
    {section === 'general' && <div className="rma-setting-group">
      <div className="pn-list pn-list--tight">
        <AppearanceSetting value={appearance} onChange={(value) => {
          if (!savePrefs({ appearance: value })) {
            setNotice('The browser could not save the color theme. It is unchanged.')
            return
          }
          setNotice(null)
          setAppearance(value)
          applyAppearance(document, value)
        }} />
      </div>
      <h2>Moreweb account</h2><p className="pv">{cloud?.account?.email ?? 'Signed in'}</p>
      <div className="rma-setting-actions"><a href="https://dash.moreweb.space/#account" target="_blank" rel="noreferrer">Manage account</a><button type="button" onClick={signOutCloud}>Sign out</button></div>
      <h2>Updates</h2>
      {prefs ? <label><input type="checkbox" checked={Boolean(prefs.auto_update)} disabled={busy} onChange={(event) => {
        void write('/prefs', 'PUT', { auto_update: event.currentTarget.checked }, 'Update preference saved.')
      }} /> Update linked apps automatically</label> : !problem && <p role="status">Loading update settings...</p>}
    </div>}
    {section === 'security' && <div className="rma-setting-group">
      <h2>Connection mode</h2>
      {prefs ? <><p>{prefs.privacy_mode === 'cloud_features' ? 'Cloud features enabled. Live requests to hosted endpoints pass through moreweb.' : 'End-to-end encrypted. Hosted endpoints are disabled.'}</p>
        <button type="button" disabled={busy} onClick={() => setConfirmation({ kind: 'mode', enable: prefs.privacy_mode !== 'cloud_features' })}>{prefs.privacy_mode === 'cloud_features' ? 'Turn off Cloud features' : 'Enable Cloud features'}</button>
      </> : !problem && <p role="status">Loading connection settings...</p>}
      <h2>Cloud MCP</h2>
      <p>Connect an MCP client to selected devices with only the permissions you choose.</p>
      {prefs?.privacy_mode === 'cloud_features' && !editor && <button type="button" onClick={() => setEditor({ endpoint: null })}>New endpoint</button>}
      {editor && <EndpointEditor endpoint={editor.endpoint} devices={machinesOf({ devices })} busy={busy} onCancel={() => setEditor(null)} onSave={(body) => {
        if (!body.scopes.length) { setProblem('Choose at least one permission.'); return }
        const id = editor.endpoint?.id
        void write(id ? '/mcp/endpoints/' + encodeURIComponent(id) : '/mcp/endpoints', id ? 'PATCH' : 'POST', body, 'Endpoint saved.', () => setEditor(null))
      }} />}
      {endpoints?.length === 0 && <p>No endpoints configured.</p>}
      {endpoints === null && !problem && <p role="status">Loading endpoints...</p>}
      {endpoints?.map((endpoint) => {
        const path = '/mcp/endpoints/' + encodeURIComponent(endpoint.id)
        return <section className="rma-endpoint" key={endpoint.id}>
          <h3>{endpoint.name}</h3><p>{endpoint.enabled ? 'Enabled' : 'Paused'}</p>
          <div className="rma-setting-actions">
            <button type="button" onClick={async () => {
              try { await navigator.clipboard.writeText(gateway.api + '/mcp/' + encodeURIComponent(endpoint.slug)); setNotice('Endpoint URL copied.') }
              catch { setProblem('Could not copy the endpoint URL.') }
            }}>Copy URL</button>
            {prefs?.privacy_mode === 'cloud_features' && <>
              <button type="button" disabled={busy} onClick={() => setEditor({ endpoint })}>Edit</button>
              <button type="button" disabled={busy} onClick={() => write(path, 'PATCH', { enabled: !endpoint.enabled }, endpoint.enabled ? 'Endpoint paused.' : 'Endpoint enabled.')}>{endpoint.enabled ? 'Pause' : 'Enable'}</button>
            </>}
            <button type="button" disabled={busy} onClick={() => setConfirmation({ kind: 'delete', path, name: endpoint.name })}>Delete</button>
          </div>
        </section>
      })}
      {confirmation && <div className="rma-endpoint" role="group" aria-label="Confirm change">
        <p>{confirmation.kind === 'delete' ? 'Delete ' + confirmation.name + '?' : confirmation.enable ? 'Enable hosted endpoints? Live MCP requests will pass through moreweb.' : 'Turn off Cloud features? This pauses every hosted endpoint.'}</p>
        <div className="rma-setting-actions"><button type="button" disabled={busy} onClick={() => {
          const clear = () => setConfirmation(null)
          if (confirmation.kind === 'delete') void write(confirmation.path, 'DELETE', null, 'Endpoint deleted.', clear)
          else void write('/prefs', 'PUT', { privacy_mode: confirmation.enable ? 'cloud_features' : 'e2ee' }, 'Connection mode saved.', clear)
        }}>{confirmation.kind === 'delete' ? 'Delete endpoint' : confirmation.enable ? 'Enable Cloud features' : 'Turn off Cloud features'}</button><button type="button" onClick={() => setConfirmation(null)}>Cancel</button></div>
      </div>}
    </div>}
    {section === 'machine' && machineSettings}
  </div>
}
