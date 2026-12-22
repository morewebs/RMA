import { useRef, useState } from 'react'
import { CaretDown, CaretLeft, Globe, Plus, Broadcast, TerminalWindow, X } from '@phosphor-icons/react'
import { usePhoneLayout } from './phone-layout.js'
import { useConsole } from './state/console.jsx'
import { useBack } from './use-back.js'
import { useDialog } from './dialog-focus.js'
import { useAnchoredPicker } from './use-anchored-picker.js'
import PickerMenu from './PickerMenu.jsx'
import { ProjectStep } from './PluginInstallReview.jsx'
import { connection, templateDraft } from './mcp-connection.js'
import { errorCopy } from './error-copy.js'
import './devices.css'
import './plugins.css'
import './mcp-form.css'

const types = [['stdio', 'Local command', TerminalWindow], ['http', 'HTTP', Globe], ['sse', 'SSE', Broadcast]]
const scopes = { machine: 'All projects', project_local: 'One project, private', project: 'One project, shared in Git' }
const protocols = { auto: 'Automatic', ...Object.fromEntries(['2025-11-25', '2025-06-18', '2025-03-26', '2024-11-05'].map(v => [v, v])) }

function Choice({ label, options, value, change }) {
  const menus = useAnchoredPicker('settings')
  return <div className="dv-host">
    {label}
    <button type="button" className="dv-select" aria-label={`${label}: ${options[value]}`} {...menus.trigger(label)}>
      {options[value]} <CaretDown size={14} />
    </button>
    {menus.isOpen(label) && <PickerMenu label={label} searchPlaceholder="Search options" groups={null} selectedId={value}
      items={Object.entries(options).map(([id, name]) => ({ id, name }))}
      onChoose={id => { menus.close(); change(id) }} {...menus.menu} />}
  </div>
}

function Values({ local, rows, change }) {
  const noun = local ? 'variable' : 'header'
  return <div className="mcp-values">
    {rows.map((row, i) => <div key={i} className="mcp-pair">
      {row.map((value, j) => <label className="dv-host" key={j}>
        {j ? 'Value' : local ? 'Variable name' : 'Header name'}
        <input dir="ltr" value={value} type={j ? 'password' : 'text'}
          aria-label={`${noun} ${i + 1} ${j ? 'value' : 'name'}`} autoComplete="off" spellCheck={false}
          placeholder={j ? undefined : local ? 'API_KEY' : 'Authorization'}
          onChange={e => change(rows.map((pair, k) => k !== i ? pair : j ? [pair[0], e.target.value] : [e.target.value, pair[1]]))} />
      </label>)}
      <button type="button" className="dv-modal-close" aria-label={`Remove ${noun} ${i + 1}`}
        onClick={() => change(rows.filter((_, k) => k !== i))}><X /></button>
    </div>)}
    <button type="button" className="mcp-add-value" onClick={() => change([...rows, ['', '']])}>
      <Plus size={14} /> {rows.length ? `Add ${noun}` : local ? 'Add environment variable' : 'Add header'}
    </button>
    {rows.length > 0 && <small>Values are stored privately on the selected machine and sent only to this server.</small>}
  </div>
}

export default function AddMcpServerModal({ onClose }) {
  const phone = usePhoneLayout()
  const { machines, mcpServers, projects = [], addMcpServer } = useConsole()
  const panelRef = useRef(null)
  const fileRef = useRef(null)
  const [d, setDraft] = useState({ transport: 'stdio', scope: 'machine', env: [], headers: [] })
  const [choosing, setChoosing] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [touched, setTouched] = useState(false)
  const back = () => {
    if (busy) return
    if (!choosing) return onClose()
    setChoosing(false)
    setError('')
  }
  useBack(!busy, onClose)
  useBack(!busy && choosing, back)
  useDialog(panelRef, back)
  const set = (key, value) => {
    setDraft(prev => ({ ...prev, [key]: value }))
    setError('')
  }
  const local = d.transport === 'stdio'
  const scoped = d.scope !== 'machine'
  // Settings already selects the daemon. Never redirect a draft's secrets to
  // another machine just because the selected one went offline.
  const targets = (machines ?? []).map(m => m.machine)
  const target = targets.find(m => m.this_machine) ?? (targets.length === 1 ? targets[0] : null)
  const machine = target?.status === 'online' ? target : null
  const name = d.name?.trim()
  const command = (local ? d.command : d.url)?.trim()
  let config, problem
  try {
    config = connection(d)
  } catch (err) {
    if (local || command) problem = errorCopy(err)
  }
  if (!machine) problem = 'This machine is offline. Reconnect it to add a server.'
  else if (name && mcpServers?.some(p => p.machine === machine.id && p.name.toLowerCase() === name.toLowerCase()))
    problem = 'A server with this name already exists on this machine.'
  const ready = machine && name && command && !problem && config && (!choosing || projects?.some(p => p.id === d.project))

  const loadTemplate = async e => {
    const file = e.target.files[0]
    e.target.value = ''
    if (!file) return
    try {
      if (file.size > 65536) throw new Error()
      setDraft(templateDraft(JSON.parse(await file.text())))
      setTouched(true)
      setError('')
      panelRef.current.querySelector('details').open = false
      panelRef.current.querySelector('.mcp-body').scrollTop = 0
    } catch {
      setError('Choose a valid RMA server template from .openremote/mcp (up to 64 KB).')
    }
  }

  const submit = async () => {
    if (!ready || busy) return
    if (scoped && !choosing) return setChoosing(true)
    setBusy(true)
    try {
      await addMcpServer(machine.id, { name, command, detail: d.detail?.trim() || '', needsKey: local && !!d.needsKey, connection: config })
      onClose()
    } catch (err) {
      setError(errorCopy(err))
      setBusy(false)
    }
  }
  const field = (key, label, placeholder, extra = {}) => <label className="dv-host">
    {label}
    <input value={d[key] ?? ''} onChange={e => set(key, e.target.value)} onBlur={() => setTouched(true)}
      autoComplete="off" spellCheck={false} placeholder={placeholder}
      dir={['command', 'args', 'url'].includes(key) ? 'ltr' : undefined} {...extra} />
  </label>
  const values = local ? 'env' : 'headers'
  const hint = d.scope === 'project'
    ? 'RMA writes a template in .openremote/mcp for you to commit. It includes the command or URL and arguments. Put secrets only in headers or environment variables.'
    : 'Only chats in this project can use the server. Nothing is written to the repository.'
  return <div className="dv-modal-backdrop" onMouseDown={e => { if (e.target === e.currentTarget) back() }}>
    <div className="dv-modal mcp-form" ref={panelRef} tabIndex={-1} role="dialog" aria-modal="true" aria-label="Add an MCP server">
      <div className="dv-modal-head">
        {phone && <button className="dv-modal-close screen-back" disabled={busy} onClick={back} aria-label="Back"><CaretLeft className="rtl-flip" /></button>}
        <h2 className="dv-modal-title">Add an MCP server</h2>
        {!phone && <button className="dv-modal-close" disabled={busy} onClick={onClose} aria-label="Close"><X weight="bold" /></button>}
      </div>
      <div className="mcp-body" hidden={choosing}>
        <fieldset disabled={busy}>
          <div className="mcp-fields">
            {field('name', 'Name', 'Team notes', { autoFocus: true })}
            <Choice label="Available in" options={scopes} value={d.scope} change={v => set('scope', v)} />
          </div>
          <div className="mcp-types" role="group" aria-label="Connection type">
            {types.map(([id, label, Icon]) => <button key={id} type="button" aria-pressed={d.transport === id}
              onClick={() => { set('transport', id); setTouched(false) }}><Icon size={16} />{label}</button>)}
          </div>
          {local ? <div className="mcp-fields mcp-command">
            {field('command', 'Command', 'npx')}
            {field('args', 'Arguments', '-y @scope/server')}
          </div> : field('url', d.transport === 'http' ? 'HTTP endpoint' : 'Server-sent events endpoint',
            `https://example.com/${d.transport === 'http' ? 'mcp' : 'sse'}`, { type: 'url' })}
          <Values key={values} local={local} rows={d[values]} change={v => set(values, v)} />
          <details onToggle={e => {
            if (e.currentTarget.open) e.currentTarget.scrollIntoView({ block: 'nearest' })
          }}>
            <summary>Advanced settings <CaretDown /></summary>
            {field('detail', 'Description (optional)', 'Search and read team notes')}
            <div className="mcp-fields">
              {field('timeout', 'Timeout (ms)', '30000', { type: 'number', min: 1, max: 3600000 })}
              {d.transport !== 'sse' && <Choice label="Protocol version" options={protocols} value={d.protocol || 'auto'}
                change={v => set('protocol', v === 'auto' ? '' : v)} />}
            </div>
            <label className="mcp-toggle"><input type="checkbox" checked={!!d.share} onChange={e => set('share', e.target.checked)} />
              <span>Share {local ? 'process' : 'connection'} within each project<small>Chats in the same project may see each other’s server state.</small></span>
            </label>
            {local && <label className="mcp-toggle"><input type="checkbox" checked={!!d.needsKey} onChange={e => set('needsKey', e.target.checked)} />
              Wait until I set up a key on the machine</label>}
          </details>
        </fieldset>
      </div>
      {choosing && <ProjectStep scope={d.scope} project={d.project} projects={projects ?? []} busy={busy}
        onProject={v => set('project', v)} hint={hint} />}
      {(error || (problem && (touched || !machine))) && <p role="alert" className="pn-error">{error || problem}</p>}
      <footer>
        {!choosing && !name && !command && !d.env.length && !d.headers.length && <>
          <input hidden type="file" accept=".json" ref={fileRef} onChange={loadTemplate} />
          <button type="button" className="mcp-import" onClick={() => fileRef.current.click()}>Import<span> template</span></button>
        </>}
        {!phone && <button type="button" className="pn-btn" onClick={back} disabled={busy}>{choosing ? 'Back' : 'Cancel'}</button>}
        <button type="button" className="pn-btn on" disabled={busy || !ready} onClick={submit}>
          {busy ? 'Adding…' : scoped && !choosing ? 'Choose project' : 'Add MCP server'}
        </button>
      </footer>
    </div>
  </div>
}
