import { useEffect, useRef, useState } from 'react'
import { CaretRight, Plus, Trash } from '@phosphor-icons/react'
import AppSelectField from './AppSelectField.jsx'
import PickerMenu from './PickerMenu.jsx'
import Toggle from './Toggle.jsx'
import { addChoices, providerName, providerRows, setProviderOn } from './app-providers.js'
import { useAnchoredPicker } from './use-anchored-picker.js'
import {
  OPENCODE_PACKAGES,
  PI_APIS,
  REDACTED_SECRET,
  apiKeyStatus,
  getIn,
  presetProviderConfig,
  providersMap,
  setIn,
  setProvidersMap,
  uniqueId,
} from './app-settings.js'

const FREEHAND_EFFORTS = ['', 'none', 'low', 'medium', 'high', 'xhigh', 'max']
const FREEHAND_TIERS = ['', 'default', 'flex', 'priority']

const FIELDS = { opencode: OpenCodeProviderFields, pi: PiProviderFields, freehand: FreehandConnectionFields }
const SHOWN = 6

function withoutSavedKey(entry) {
  if (entry?.apiKey === REDACTED_SECRET) return { ...entry, apiKey: '' }
  if (entry?.settings?.apiKey === REDACTED_SECRET) return { ...entry, settings: { ...entry.settings, apiKey: '' } }
  return entry
}

/** A server the person set up from nothing, in the shape the App keeps. */
function blankEntry(appId, id) {
  const { config } = presetProviderConfig(appId, 'openai-compatible')
  if (appId === 'pi') return { ...config, apiKey: '' }
  return appId === 'opencode' ? { ...config, name: id, settings: { ...config.settings, apiKey: '' } } : { ...config, name: id }
}

/**
 * Every provider the App can use, one line each: who is signed in, whether it
 * has a key, how many models. A line opens to what can be changed about it.
 * `onChange` is one press and is saved at once, as `onAuth` is for sign-ins and
 * keys. `onEdit` is a server's own form, which waits for Save.
 */
export default function AppProviders({ appId, appName, settings, modelsConfig, view, busy, notice, onDismiss, onChange, onEdit, onAuth, onSignIn, onFindServer, onOpenFile }) {
  const entries = providersMap(appId, settings, modelsConfig)
  const rows = providerRows(appId, { settings, modelsConfig, view })
  const [open, setOpen] = useState(null)
  const [all, setAll] = useState(false)
  const [keyFor, setKeyFor] = useState(null)
  const picker = useAnchoredPicker('app-provider')
  const addButton = useRef(null)
  const title = appId === 'freehand' ? 'Connections' : 'Providers'
  // One that was just added is last, and must be in view.
  const shown = all || rows.length <= SHOWN + 1 ? rows : rows.filter((row, at) => at < SHOWN || row.id === open)

  const updateMap = (next, base = settings) => onEdit(setProvidersMap(appId, base, modelsConfig, next))

  const addEntry = (id, entry) => {
    updateMap({ ...entries, [id]: entry })
    setOpen(id)
  }

  const add = (choice) => {
    picker.close()
    const [kind, name] = choice.split(':')
    const taken = new Set(rows.map((row) => row.id))
    if (kind === 'sign-in') onSignIn()
    else if (kind === 'find') onFindServer()
    else if (kind === 'key') setKeyFor({ id: name, fixed: Boolean(name) })
    else if (kind === 'blank') {
      const id = uniqueId(taken, appId === 'freehand' ? 'connection' : 'custom')
      addEntry(id, blankEntry(appId, id))
    } else {
      const preset = presetProviderConfig(appId, name, taken)
      addEntry(preset.id, preset.config)
    }
  }

  const removeEntry = (id) => {
    const next = { ...entries }
    delete next[id]
    setOpen(null)
    updateMap(next, appId === 'freehand' && settings?.active_connection === id ? setIn(settings, ['active_connection'], '') : settings)
  }

  const renameEntry = (from, typed) => {
    const id = typed.trim()
    if (!id || id === from || Object.hasOwn(entries, id)) return
    setOpen(id)
    // A saved key is kept under the old ID and cannot be read here, so it is asked for again.
    updateMap(Object.fromEntries(Object.entries(entries).map(([key, entry]) => (key === from ? [id, withoutSavedKey(entry)] : [key, entry]))),
      appId === 'freehand' && settings?.active_connection === from ? setIn(settings, ['active_connection'], id) : settings)
  }

  const Fields = FIELDS[appId]
  return (
    <section className="as-group as-providers" aria-label={title}>
      <div className="as-group-head">
        <h4>{title}</h4>
        <button type="button" className="dv-act" ref={addButton} {...picker.trigger('add')}><Plus size={14} aria-hidden="true" />Add</button>
        {picker.isOpen('add') && (
          <PickerMenu label={`Add to ${appName}`} searchPlaceholder="Search providers" groups={[]}
            items={addChoices(appId, { signIn: Boolean(onSignIn), find: Boolean(onFindServer) })} onChoose={add} {...picker.menu} />
        )}
      </div>
      <div className="as-card">
        {keyFor && (
          <KeyForm appId={appId} {...keyFor} busy={busy}
            onCancel={() => { setKeyFor(null); onDismiss(); addButton.current?.focus() }}
            onSave={async (id, secret) => {
              const saved = await onAuth({ action: 'set_api_key', provider: id, api_key: secret }, `Saved the key for ${providerName(id)}`)
              if (!saved) return
              setKeyFor(null)
              setOpen(id)
            }} />
        )}
        {keyFor && notice && <p className="dv-as-error-line" role="alert">{notice}</p>}
        {!rows.length && !keyFor && <p className="as-note as-empty">{appId === 'opencode' ? 'OpenCode uses its own free models until you add one.' : 'None yet.'}</p>}
        {shown.map((row) => (
          <details className="stg-fold as-provider" key={row.id} open={open === row.id} data-off={!row.on || undefined}
            onToggle={({ currentTarget }) => {
              if (currentTarget.open) setOpen(row.id)
              else setOpen((now) => (now === row.id ? null : now))
            }}>
            <summary className="stg-fold-head as-row as-row-link">
              <span className="as-label pv">{row.name}</span>
              <span className="as-value"><span className="pv">{row.detail}</span>{row.active ? ' · In use' : ''}{row.on ? '' : ' · Off'}</span>
              <CaretRight size={13} className="stg-fold-caret" aria-hidden="true" />
            </summary>
            <div className="stg-fold-body">
              {appId === 'opencode' && (
                <div className="as-row">
                  <span className="as-label">Use this provider</span>
                  <Toggle checked={row.on} label={`Use ${row.name}`} onChange={() => onChange({ settings: setProviderOn(settings, row.id, !row.on), modelsConfig })} />
                </div>
              )}
              {row.accounts.map((account) => <AccountRow key={account.id ?? 'chatgpt'} account={account} canUse={appId !== 'pi'} busy={busy} onAuth={onAuth} />)}
              {!row.entry && row.keys.map((key) => (
                <div className="as-row" key={key.name}>
                  <span className="as-label">API key</span>
                  <button type="button" className="dv-act" disabled={busy} onClick={() => setKeyFor({ id: row.id, fixed: true })}>Replace</button>
                  <button type="button" className="dv-act" disabled={busy}
                    onClick={() => onAuth({ action: 'remove_api_key', provider: key.provider || key.name }, `Removed the key for ${row.name}`)}>Remove</button>
                </div>
              ))}
              {row.older && (
                <div className="as-row">
                  <span className="as-label">Set up in the config file</span>
                  <button type="button" className="dv-act" onClick={onOpenFile}>Open the file</button>
                </div>
              )}
              {row.entry && open === row.id && (
                <div className="as-provider-fields">
                  <Fields id={row.id} entry={row.entry} onRename={(id) => renameEntry(row.id, id)}
                    onPatch={(entry) => updateMap({ ...entries, [row.id]: entry })} />
                  <div className="as-provider-actions">
                    {appId === 'freehand' && !row.active && (
                      <button type="button" className="dv-act" onClick={() => onChange({ settings: setIn(settings, ['active_connection'], row.id), modelsConfig })}>Use this connection</button>
                    )}
                    <button type="button" className="dv-act dv-apps-danger" onClick={() => removeEntry(row.id)}><Trash size={14} aria-hidden="true" />Remove</button>
                  </div>
                </div>
              )}
            </div>
          </details>
        ))}
        {shown.length < rows.length && (
          <button type="button" className="as-row as-add" onClick={() => setAll(true)}>Show all {rows.length}</button>
        )}
      </div>
      {((!keyFor && notice) || view.auth?.probe_error) && (
        <p className="dv-as-error-line" role="status">{(!keyFor && notice) || view.auth.probe_error}</p>
      )}
    </section>
  )
}

function AccountRow({ account, canUse, busy, onAuth }) {
  const name = account.label || account.id
  return (
    <div className="as-row">
      <span className="as-label"><span className="pv">{name}</span>{account.active && account.id && <small>In use</small>}</span>
      {!account.active && canUse && (
        <button type="button" className="dv-act" disabled={busy} aria-label={`Use ${name}`}
          onClick={() => onAuth({ action: 'switch_credential', provider: account.provider, credential_id: account.id }, `Now using ${name}`)}>Use</button>
      )}
      <button type="button" className="dv-act" disabled={busy} aria-label={`Sign out ${name}`}
        onClick={() => onAuth({ action: 'sign_out_chatgpt', provider: account.provider, ...(account.id ? { credential_id: account.id } : {}) }, `Signed out ${name}`)}>Sign out</button>
    </div>
  )
}

/** A key, and the provider's name where it is not one from the list. */
function KeyForm({ appId, id, fixed, busy, onSave, onCancel }) {
  const [name, setName] = useState(id)
  const [secret, setSecret] = useState('')
  const provider = fixed ? id : name.trim()
  const naming = appId === 'freehand' ? 'Variable, like OPENAI_API_KEY' : 'Provider ID, like cerebras'
  const first = useRef(null)
  useEffect(() => { first.current?.focus() }, [id, fixed])
  return (
    <form className="as-row as-key-form"
      onSubmit={(event) => {
        event.preventDefault()
        if (provider && secret.trim()) onSave(provider, secret.trim())
      }}
      onKeyDown={(event) => {
        if (event.key !== 'Escape') return
        event.preventDefault()
        event.stopPropagation()
        onCancel()
      }}>
      {fixed ? <span className="as-label">{providerName(id)}</span>
        : <input ref={first} type="text" className="dv-as-input pv" value={name} spellCheck={false} aria-label={naming} placeholder={naming}
          onChange={({ target }) => setName(target.value)} />}
      <input ref={fixed ? first : undefined} type="password" className="dv-as-input" value={secret} autoComplete="off"
        aria-label={`API key for ${providerName(provider) || 'the provider'}`} placeholder="Paste its key" onChange={({ target }) => setSecret(target.value)} />
      <span className="as-key-actions">
        <button type="button" className="dv-act" onClick={onCancel}>Cancel</button>
        <button type="submit" className="dv-act dv-apps-primary" disabled={busy || !provider || !secret.trim()}>Save key</button>
      </span>
    </form>
  )
}

function SecretKeyInput({ appId, value, placeholder, onChange }) {
  const status = apiKeyStatus(appId, value)
  const display = value === REDACTED_SECRET ? '' : (value ?? '')
  return (
    <div className="dv-as-secret-row">
      <input
        type="password"
        className="dv-as-input"
        value={display}
        onChange={(e) => onChange(e.target.value)}
        placeholder={status.kind === 'saved' ? 'Saved. Type a new one to replace it' : placeholder}
        autoComplete="off"
        spellCheck={false}
      />
      {value === REDACTED_SECRET ? (
        <button type="button" className="dv-as-mini" onClick={() => onChange('')}>
          Clear key
        </button>
      ) : null}
    </div>
  )
}

function PiProviderFields({ id, entry, onRename, onPatch }) {
  const [idDraft, setIdDraft] = useState(id)
  const models = Array.isArray(entry.models) ? entry.models : []
  const updateField = (key, val) => {
    const next = { ...entry }
    if (val === '' || val === undefined) delete next[key]
    else next[key] = val
    onPatch(next)
  }

  const updateModel = (idx, nextModel) => {
    const copy = models.slice()
    copy[idx] = nextModel
    onPatch({ ...entry, models: copy })
  }

  const addModel = () => {
    onPatch({
      ...entry,
      models: [
        ...models,
        { id: `model-${models.length + 1}`, name: 'New Model', reasoning: false, input: ['text'], contextWindow: 128000, maxTokens: 16384 },
      ],
    })
  }

  const removeModel = (idx) => {
    onPatch({ ...entry, models: models.filter((_, i) => i !== idx) })
  }

  return (
    <>
      <div className="dv-as-grid">
        <label className="dv-as-field">
          <span>Provider ID</span>
          <input
            type="text"
            className="dv-as-input pv"
            value={idDraft}
            onChange={(e) => setIdDraft(e.target.value)}
            onBlur={() => onRename(idDraft)}
          />
        </label>
        <label className="dv-as-field">
          <span>API format</span>
          <AppSelectField
            label="API format"
            value={entry.api ?? 'openai-completions'}
            options={PI_APIS}
            onChange={(val) => updateField('api', val)}
          />
        </label>
        <label className="dv-as-field dv-as-span-2">
          <span>Base URL</span>
          <input
            type="url"
            className="dv-as-input pv"
            value={entry.baseUrl ?? ''}
            onChange={(e) => updateField('baseUrl', e.target.value)}
            placeholder="http://127.0.0.1:11434/v1"
          />
        </label>
        <label className="dv-as-field dv-as-span-2">
          <span>API key, or the variable that holds it</span>
          <SecretKeyInput
            appId="pi"
            value={entry.apiKey ?? ''}
            placeholder="OPENAI_API_KEY"
            onChange={(val) => updateField('apiKey', val)}
          />
        </label>
        <label className="dv-as-checkbox dv-as-span-2">
          <input
            type="checkbox"
            checked={Boolean(entry.authHeader)}
            onChange={(e) => updateField('authHeader', e.target.checked ? true : undefined)}
          />
          <span>Send the key as a bearer token</span>
        </label>
      </div>

      <div className="dv-as-models-block">
        <div className="dv-as-models-head">
          <h5>Models ({models.length})</h5>
          <button type="button" className="dv-as-mini" onClick={addModel}>
            <Plus size={12} aria-hidden="true" />Add model
          </button>
        </div>
        {models.map((m, idx) => (
          <div className="dv-as-model-row" key={idx}>
            <div className="dv-as-grid">
              <label className="dv-as-field">
                <span>Model ID</span>
                <input
                  type="text"
                  className="dv-as-input pv"
                  value={m.id ?? ''}
                  onChange={(e) => updateModel(idx, { ...m, id: e.target.value })}
                />
              </label>
              <label className="dv-as-field">
                <span>Display name</span>
                <input
                  type="text"
                  className="dv-as-input"
                  value={m.name ?? ''}
                  onChange={(e) => updateModel(idx, { ...m, name: e.target.value })}
                />
              </label>
              <label className="dv-as-field">
                <span>Context window</span>
                <input
                  type="number"
                  className="dv-as-input"
                  min={1024}
                  value={m.contextWindow ?? ''}
                  onChange={(e) => updateModel(idx, { ...m, contextWindow: e.target.value ? Number(e.target.value) : undefined })}
                />
              </label>
              <label className="dv-as-field">
                <span>Max output tokens</span>
                <input
                  type="number"
                  className="dv-as-input"
                  min={256}
                  value={m.maxTokens ?? ''}
                  onChange={(e) => updateModel(idx, { ...m, maxTokens: e.target.value ? Number(e.target.value) : undefined })}
                />
              </label>
            </div>
            <div className="dv-as-model-flags">
              <label className="dv-as-checkbox">
                <input
                  type="checkbox"
                  checked={Boolean(m.reasoning)}
                  onChange={(e) => updateModel(idx, { ...m, reasoning: e.target.checked })}
                />
                <span>Reasoning</span>
              </label>
              <label className="dv-as-checkbox">
                <input
                  type="checkbox"
                  checked={Array.isArray(m.input) && m.input.includes('image')}
                  onChange={(e) => updateModel(idx, { ...m, input: e.target.checked ? ['text', 'image'] : ['text'] })}
                />
                <span>Images</span>
              </label>
              <button
                type="button"
                className="dv-as-mini danger"
                onClick={() => removeModel(idx)}
              >
                <Trash size={12} aria-hidden="true" />Remove model
              </button>
            </div>
          </div>
        ))}
      </div>
    </>
  )
}

function OpenCodeProviderFields({ id, entry, onRename, onPatch }) {
  const [idDraft, setIdDraft] = useState(id)
  const models = entry.models && typeof entry.models === 'object' ? entry.models : {}
  const modelIds = Object.keys(models)

  const setSetting = (key, val) => {
    const nextSettings = { ...(entry.settings ?? {}) }
    if (val === '' || val === undefined) delete nextSettings[key]
    else nextSettings[key] = val
    onPatch({ ...entry, settings: nextSettings })
  }

  const updateModel = (mId, nextModel) => {
    onPatch({ ...entry, models: { ...models, [mId]: nextModel } })
  }

  const renameModel = (oldId, rawNext) => {
    const clean = rawNext.trim()
    if (!clean || clean === oldId || Object.hasOwn(models, clean)) return
    const next = {}
    for (const [k, v] of Object.entries(models)) {
      next[k === oldId ? clean : k] = v
    }
    onPatch({ ...entry, models: next })
  }

  const addModel = () => {
    const mId = uniqueId(new Set(modelIds), 'model')
    onPatch({
      ...entry,
      models: {
        ...models,
        [mId]: {
          name: 'New Model',
          limit: { context: 128000, output: 16384 },
          capabilities: { reasoning: false, attachment: false, toolcall: true },
        },
      },
    })
  }

  const removeModel = (mId) => {
    const next = { ...models }
    delete next[mId]
    onPatch({ ...entry, models: next })
  }

  return (
    <>
      <div className="dv-as-grid">
        <label className="dv-as-field">
          <span>Provider ID</span>
          <input
            type="text"
            className="dv-as-input pv"
            value={idDraft}
            onChange={(e) => setIdDraft(e.target.value)}
            onBlur={() => onRename(idDraft)}
          />
        </label>
        <label className="dv-as-field">
          <span>Display name</span>
          <input
            type="text"
            className="dv-as-input"
            value={entry.name ?? ''}
            onChange={(e) => onPatch({ ...entry, name: e.target.value })}
          />
        </label>
        <label className="dv-as-field">
          <span>SDK package</span>
          <AppSelectField
            label="SDK package"
            value={entry.package ?? '@ai-sdk/openai-compatible'}
            options={OPENCODE_PACKAGES}
            onChange={(val) => onPatch({ ...entry, package: val })}
          />
        </label>
        <label className="dv-as-field">
          <span>Base URL</span>
          <input
            type="url"
            className="dv-as-input pv"
            value={getIn(entry, ['settings', 'baseURL'], '')}
            onChange={(e) => setSetting('baseURL', e.target.value)}
            placeholder="https://api.example.com/v1"
          />
        </label>
        <label className="dv-as-field dv-as-span-2">
          <span>API key, or the variable that holds it</span>
          <SecretKeyInput
            appId="opencode"
            value={getIn(entry, ['settings', 'apiKey'], '')}
            placeholder="{env:OPENAI_API_KEY}"
            onChange={(val) => setSetting('apiKey', val)}
          />
        </label>
      </div>

      <div className="dv-as-models-block">
        <div className="dv-as-models-head">
          <h5>Models ({modelIds.length})</h5>
          <button type="button" className="dv-as-mini" onClick={addModel}>
            <Plus size={12} aria-hidden="true" />Add model
          </button>
        </div>
        {modelIds.map((mId) => {
          const m = models[mId] ?? {}
          return (
            <OpenCodeModelRow
              key={mId}
              modelId={mId}
              model={m}
              onRename={(nextId) => renameModel(mId, nextId)}
              onChange={(nextModel) => updateModel(mId, nextModel)}
              onRemove={() => removeModel(mId)}
            />
          )
        })}
      </div>
    </>
  )
}

function OpenCodeModelRow({ modelId, model, onRename, onChange, onRemove }) {
  const [idDraft, setIdDraft] = useState(modelId)
  const caps = model.capabilities ?? {}
  const limit = model.limit ?? {}
  return (
    <div className="dv-as-model-row">
      <div className="dv-as-grid">
        <label className="dv-as-field">
          <span>Model ID</span>
          <input
            type="text"
            className="dv-as-input pv"
            value={idDraft}
            onChange={(e) => setIdDraft(e.target.value)}
            onBlur={() => onRename(idDraft)}
          />
        </label>
        <label className="dv-as-field">
          <span>Display name</span>
          <input
            type="text"
            className="dv-as-input"
            value={model.name ?? ''}
            onChange={(e) => onChange({ ...model, name: e.target.value })}
          />
        </label>
        <label className="dv-as-field">
          <span>ID at the provider</span>
          <input
            type="text"
            className="dv-as-input pv"
            value={model.modelID ?? ''}
            placeholder={modelId}
            onChange={(e) => onChange({ ...model, modelID: e.target.value || undefined })}
          />
        </label>
        <div className="dv-as-pair">
          <label className="dv-as-field">
            <span>Context</span>
            <input
              type="number"
              className="dv-as-input"
              value={limit.context ?? ''}
              onChange={(e) => onChange({
                ...model,
                limit: { ...limit, context: e.target.value ? Number(e.target.value) : undefined },
              })}
            />
          </label>
          <label className="dv-as-field">
            <span>Output</span>
            <input
              type="number"
              className="dv-as-input"
              value={limit.output ?? ''}
              onChange={(e) => onChange({
                ...model,
                limit: { ...limit, output: e.target.value ? Number(e.target.value) : undefined },
              })}
            />
          </label>
        </div>
      </div>
      <div className="dv-as-model-flags">
        <label className="dv-as-checkbox">
          <input
            type="checkbox"
            checked={Boolean(caps.reasoning)}
            onChange={(e) => onChange({ ...model, capabilities: { ...caps, reasoning: e.target.checked } })}
          />
          <span>Reasoning</span>
        </label>
        <label className="dv-as-checkbox">
          <input
            type="checkbox"
            checked={Boolean(caps.attachment)}
            onChange={(e) => onChange({ ...model, capabilities: { ...caps, attachment: e.target.checked } })}
          />
          <span>Images</span>
        </label>
        <label className="dv-as-checkbox">
          <input
            type="checkbox"
            checked={caps.toolcall !== false}
            onChange={(e) => onChange({ ...model, capabilities: { ...caps, toolcall: e.target.checked } })}
          />
          <span>Tool calls</span>
        </label>
        <label className="dv-as-checkbox">
          <input
            type="checkbox"
            checked={Boolean(model.disabled)}
            onChange={(e) => onChange({ ...model, disabled: e.target.checked })}
          />
          <span>Disabled</span>
        </label>
        <button type="button" className="dv-as-mini danger" onClick={onRemove}>
          <Trash size={12} aria-hidden="true" />Remove
        </button>
      </div>
    </div>
  )
}

function FreehandConnectionFields({ id, entry, onRename, onPatch }) {
  const [idDraft, setIdDraft] = useState(id)
  const cfg = entry.config ?? {}
  const setCfg = (key, val) => {
    const nextCfg = { ...cfg }
    if (val === '' || val === undefined) delete nextCfg[key]
    else nextCfg[key] = val
    onPatch({ ...entry, config: nextCfg })
  }

  return (
    <div className="dv-as-grid">
      <label className="dv-as-field">
        <span>Connection ID</span>
        <input
          type="text"
          className="dv-as-input pv"
          value={idDraft}
          onChange={(e) => setIdDraft(e.target.value)}
          onBlur={() => onRename(idDraft)}
        />
      </label>
      <label className="dv-as-field">
        <span>Connection name</span>
        <input
          type="text"
          className="dv-as-input"
          value={entry.name ?? ''}
          onChange={(e) => onPatch({ ...entry, name: e.target.value })}
        />
      </label>
      <label className="dv-as-field">
        <span>Provider</span>
        <input
          type="text"
          className="dv-as-input pv"
          value={cfg.provider ?? ''}
          placeholder="openai or anthropic"
          onChange={(e) => setCfg('provider', e.target.value)}
        />
      </label>
      <label className="dv-as-field">
        <span>Model</span>
        <input
          type="text"
          className="dv-as-input pv"
          value={cfg.model ?? ''}
          placeholder="gpt-5 or claude-sonnet-4"
          onChange={(e) => setCfg('model', e.target.value)}
        />
      </label>
      <label className="dv-as-field">
        <span>Base URL</span>
        <input
          type="url"
          className="dv-as-input pv"
          value={cfg.api_base ?? ''}
          placeholder="https://api.openai.com/v1"
          onChange={(e) => setCfg('api_base', e.target.value)}
        />
      </label>
      <label className="dv-as-field">
        <span>Key variable</span>
        <input
          type="text"
          className="dv-as-input pv"
          value={cfg.api_key_env ?? ''}
          placeholder="OPENAI_API_KEY"
          onChange={(e) => setCfg('api_key_env', e.target.value)}
        />
      </label>
      <label className="dv-as-field">
        <span>Reasoning effort</span>
        <AppSelectField
          label="Reasoning effort"
          value={cfg.reasoning_effort ?? ''}
          options={FREEHAND_EFFORTS.map((opt) => ({ id: opt, label: opt || 'Default' }))}
          onChange={(val) => setCfg('reasoning_effort', val)}
        />
      </label>
      <label className="dv-as-field">
        <span>Service tier</span>
        <AppSelectField
          label="Service tier"
          value={cfg.service_tier ?? ''}
          options={FREEHAND_TIERS.map((opt) => ({ id: opt, label: opt || 'Default' }))}
          onChange={(val) => setCfg('service_tier', val)}
        />
      </label>
      <label className="dv-as-field dv-as-span-2">
        <span>Auth mode</span>
        <AppSelectField
          label="Auth mode"
          value={cfg.auth ?? 'auto'}
          options={[
            { id: 'auto', label: 'Automatic' },
            { id: 'chatgpt', label: 'ChatGPT plan' },
            { id: 'api_key', label: 'API key' },
          ]}
          onChange={(val) => setCfg('auth', val === 'auto' ? '' : val)}
        />
      </label>
    </div>
  )
}
