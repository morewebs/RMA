import { useState } from 'react'
import { CaretDown, CaretRight, Plus, Trash } from '@phosphor-icons/react'
import AppSelectField from './AppSelectField.jsx'
import {
  OPENCODE_PACKAGES,
  PI_APIS,
  REDACTED_SECRET,
  apiKeyStatus,
  getIn,
  presetProviderConfig,
  providerPresets,
  providersMap,
  setIn,
  setProvidersMap,
  uniqueId,
} from './app-settings.js'
import ExposureHint from './ExposureHint.jsx'

const FREEHAND_EFFORTS = ['', 'none', 'low', 'medium', 'high', 'xhigh', 'max']
const FREEHAND_TIERS = ['', 'default', 'flex', 'priority']

export default function AppProvidersEditor({ appId, settings, modelsConfig, onChange }) {
  const entries = providersMap(appId, settings, modelsConfig)
  const existingIds = new Set(Object.keys(entries))
  const [expanded, setExpanded] = useState(() => new Set())
  const [newId, setNewId] = useState('')

  const updateMap = (nextMap) => {
    onChange(setProvidersMap(appId, settings, modelsConfig, nextMap))
  }

  const toggleExpand = (id) => {
    setExpanded((prev) => {
      const next = new Set(prev)
      if (next.has(id)) next.delete(id)
      else next.add(id)
      return next
    })
  }

  const addPreset = (presetId) => {
    const preset = presetProviderConfig(appId, presetId, existingIds)
    updateMap({ ...entries, [preset.id]: preset.config })
    setExpanded((prev) => new Set(prev).add(preset.id))
  }

  const addBlank = (event) => {
    event.preventDefault()
    const id = uniqueId(existingIds, newId || (appId === 'freehand' ? 'connection' : 'custom'))
    setNewId('')
    let config
    if (appId === 'pi') {
      config = {
        baseUrl: 'https://api.example.com/v1',
        api: 'openai-completions',
        apiKey: '',
        models: [{ id: 'custom-model', name: 'Custom Model', reasoning: false, input: ['text'], contextWindow: 128000, maxTokens: 16384 }],
      }
    } else if (appId === 'opencode') {
      config = {
        name: id,
        package: '@ai-sdk/openai-compatible',
        settings: { baseURL: 'https://api.example.com/v1', apiKey: '' },
        models: {
          'custom-model': {
            name: 'Custom Model',
            limit: { context: 128000, output: 16384 },
            capabilities: { reasoning: false, attachment: false, toolcall: true },
          },
        },
      }
    } else {
      config = {
        name: id,
        config: {
          provider: 'openai',
          model: 'gpt-4o',
          api_base: 'https://api.openai.com/v1',
          api_key_env: 'OPENAI_API_KEY',
          auth: 'api_key',
        },
      }
    }
    updateMap({ ...entries, [id]: config })
    setExpanded((prev) => new Set(prev).add(id))
  }

  const removeEntry = (id) => {
    const next = { ...entries }
    delete next[id]
    let nextSettings = settings
    if (appId === 'freehand' && settings?.active_connection === id) {
      nextSettings = setIn(settings, ['active_connection'], '')
    }
    onChange(setProvidersMap(appId, nextSettings, modelsConfig, next))
  }

  const patchEntry = (id, nextEntry) => {
    updateMap({ ...entries, [id]: nextEntry })
  }

  const renameEntry = (oldId, rawNext) => {
    const clean = rawNext.trim()
    if (!clean || clean === oldId || Object.hasOwn(entries, clean)) return
    const next = {}
    for (const [k, v] of Object.entries(entries)) {
      next[k === oldId ? clean : k] = v
    }
    let nextSettings = settings
    if (appId === 'freehand' && settings?.active_connection === oldId) {
      nextSettings = setIn(settings, ['active_connection'], clean)
    }
    setExpanded((prev) => {
      const updated = new Set(prev)
      if (updated.delete(oldId)) updated.add(clean)
      return updated
    })
    onChange(setProvidersMap(appId, nextSettings, modelsConfig, next))
  }

  const ids = Object.keys(entries)
  const noun = appId === 'freehand' ? 'connection' : 'provider'

  return (
    <div className="dv-as-section">
      <div className="dv-as-subhead">
        <div>
          <h4>{appId === 'freehand' ? 'Saved connections' : 'Custom providers & models'}</h4>
          <p>
            {appId === 'pi'
              ? 'Stored in models.json. Add local runtimes (Ollama, LM Studio) or custom endpoints and define each model.'
              : appId === 'opencode'
                ? 'Stored in opencode.json under providers. Define custom base URLs, API keys, and model limits.'
                : 'Stored in config.json under connections. Switch quickly between local servers, API providers, or ChatGPT.'}
          </p>
        </div>
      </div>

      <div className="dv-as-presets" role="group" aria-label={`Quick-add ${noun} presets`}>
        {providerPresets(appId).map((preset) => (
          <button
            key={preset.id}
            type="button"
            className="dv-as-chip"
            onClick={() => addPreset(preset.id)}
          >
            <Plus size={12} aria-hidden="true" />
            {preset.label}
          </button>
        ))}
      </div>

      <form className="dv-as-add-row" onSubmit={addBlank}>
        <input
          type="text"
          className="dv-as-input"
          value={newId}
          onChange={(e) => setNewId(e.target.value)}
          placeholder={appId === 'freehand' ? 'New connection id (e.g. azure-west)' : 'New provider id (e.g. together)'}
          aria-label={`New ${noun} id`}
        />
        <button type="submit" className="dv-act">
          <Plus size={14} aria-hidden="true" />Add {noun}
        </button>
      </form>

      {ids.length === 0 ? (
        <div className="dv-as-empty">
          No custom {noun}s configured yet. Use a preset above or add one by id.
        </div>
      ) : (
        <div className="dv-as-cards">
          {ids.map((id) => {
            const entry = entries[id] ?? {}
            const isOpen = expanded.has(id)
            if (appId === 'freehand') {
              const active = settings?.active_connection === id
              const cfg = entry.config ?? {}
              return (
                <div className="dv-as-card" key={id}>
                  <div className="dv-as-card-head">
                    <button
                      type="button"
                      className="dv-as-card-toggle"
                      aria-expanded={isOpen}
                      onClick={() => toggleExpand(id)}
                    >
                      {isOpen ? <CaretDown size={14} /> : <CaretRight className="rtl-flip" size={14} />}
                      <span className="dv-as-card-title">{entry.name || id}</span>
                      {entry.name && entry.name !== id && <code className="dv-as-badge pv">{id}</code>}
                      {active && <span className="dv-as-pill active">Active</span>}
                      {cfg.model && <span className="dv-as-meta pv">{cfg.model}</span>}
                    </button>
                    <div className="dv-as-card-actions">
                      {!active && (
                        <button
                          type="button"
                          className="dv-as-mini"
                          onClick={() => onChange({ settings: setIn(settings, ['active_connection'], id), modelsConfig })}
                        >
                          Set active
                        </button>
                      )}
                      <button
                        type="button"
                        className="dv-as-mini danger"
                        title={`Remove ${id}`}
                        aria-label={`Remove ${id}`}
                        onClick={() => removeEntry(id)}
                      >
                        <Trash size={13} />
                      </button>
                    </div>
                  </div>
                  {isOpen && (
                    <div className="dv-as-card-body">
                      <FreehandConnectionFields
                        id={id}
                        entry={entry}
                        onRename={(nextId) => renameEntry(id, nextId)}
                        onPatch={(nextEntry) => patchEntry(id, nextEntry)}
                      />
                    </div>
                  )}
                </div>
              )
            }

            if (appId === 'pi') {
              const models = Array.isArray(entry.models) ? entry.models : []
              const keyInfo = apiKeyStatus('pi', entry.apiKey)
              return (
                <div className="dv-as-card" key={id}>
                  <div className="dv-as-card-head">
                    <button
                      type="button"
                      className="dv-as-card-toggle"
                      aria-expanded={isOpen}
                      onClick={() => toggleExpand(id)}
                    >
                      {isOpen ? <CaretDown size={14} /> : <CaretRight className="rtl-flip" size={14} />}
                      <span className="dv-as-card-title pv">{id}</span>
                      <span className="dv-as-meta">{models.length} {models.length === 1 ? 'model' : 'models'}</span>
                      <span className={`dv-as-pill ${keyInfo.kind}`}>{keyInfo.label}</span>
                    </button>
                    <div className="dv-as-card-actions">
                      <button
                        type="button"
                        className="dv-as-mini danger"
                        title={`Remove ${id}`}
                        aria-label={`Remove ${id}`}
                        onClick={() => removeEntry(id)}
                      >
                        <Trash size={13} />
                      </button>
                    </div>
                  </div>
                  {isOpen && (
                    <div className="dv-as-card-body">
                      <PiProviderFields
                        id={id}
                        entry={entry}
                        onRename={(nextId) => renameEntry(id, nextId)}
                        onPatch={(nextEntry) => patchEntry(id, nextEntry)}
                      />
                    </div>
                  )}
                </div>
              )
            }

            const ocModels = entry.models && typeof entry.models === 'object' ? Object.keys(entry.models) : []
            const keyInfo = apiKeyStatus('opencode', getIn(entry, ['settings', 'apiKey'], ''))
            return (
              <div className="dv-as-card" key={id}>
                <div className="dv-as-card-head">
                  <button
                    type="button"
                    className="dv-as-card-toggle"
                    aria-expanded={isOpen}
                    onClick={() => toggleExpand(id)}
                  >
                    {isOpen ? <CaretDown size={14} /> : <CaretRight className="rtl-flip" size={14} />}
                    <span className="dv-as-card-title">{entry.name || id}</span>
                    {entry.name && entry.name !== id && <code className="dv-as-badge pv">{id}</code>}
                    <span className="dv-as-meta">{ocModels.length} {ocModels.length === 1 ? 'model' : 'models'}</span>
                    <span className={`dv-as-pill ${keyInfo.kind}`}>{keyInfo.label}</span>
                  </button>
                  <div className="dv-as-card-actions">
                    <button
                      type="button"
                      className="dv-as-mini danger"
                      title={`Remove ${id}`}
                      aria-label={`Remove ${id}`}
                      onClick={() => removeEntry(id)}
                    >
                      <Trash size={13} />
                    </button>
                  </div>
                </div>
                {isOpen && (
                  <div className="dv-as-card-body">
                    <OpenCodeProviderFields
                      id={id}
                      entry={entry}
                      onRename={(nextId) => renameEntry(id, nextId)}
                      onPatch={(nextEntry) => patchEntry(id, nextEntry)}
                    />
                  </div>
                )}
              </div>
            )
          })}
        </div>
      )}
    </div>
  )
}

// The placeholder keys local servers accept are not secrets worth warning about.
const sendsKey = (value) => Boolean(value?.trim?.()) && !['ollama', 'lm-studio'].includes(value)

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
        dir="ltr"
        placeholder={status.kind === 'saved' ? 'Saved secret (enter new key to replace)' : placeholder}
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
          <span>Wire API</span>
          <AppSelectField
            label="Wire API"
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
            dir="ltr"
            placeholder="http://127.0.0.1:11434/v1"
            aria-label="Base URL"
          />
          <ExposureHint url={entry.baseUrl} hasKey={sendsKey(entry.apiKey)} />
        </label>
        <label className="dv-as-field dv-as-span-2">
          <span>API key or environment variable name (e.g. OPENAI_API_KEY)</span>
          <SecretKeyInput
            appId="pi"
            value={entry.apiKey ?? ''}
            dir="ltr"
            placeholder="ENV_VAR_NAME or literal API key"
            onChange={(val) => updateField('apiKey', val)}
          />
        </label>
        <label className="dv-as-checkbox dv-as-span-2">
          <input
            type="checkbox"
            checked={Boolean(entry.authHeader)}
            onChange={(e) => updateField('authHeader', e.target.checked ? true : undefined)}
          />
          <span>Send Bearer Authorization header automatically</span>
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
                <span>Vision (images)</span>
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
            dir="ltr"
            aria-label="Base URL"
            placeholder="https://api.example.com/v1"
          />
          <ExposureHint url={getIn(entry, ['settings', 'baseURL'], '')} hasKey={sendsKey(getIn(entry, ['settings', 'apiKey'], ''))} />
        </label>
        <label className="dv-as-field dv-as-span-2">
          <span>API key or {'{env:VAR_NAME}'}</span>
          <SecretKeyInput
            appId="opencode"
            value={getIn(entry, ['settings', 'apiKey'], '')}
            dir="ltr"
            placeholder="{env:OPENAI_API_KEY} or literal API key"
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
          <span>Model key</span>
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
          <span>Upstream modelID override</span>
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
          dir="ltr" placeholder="gpt-5 or claude-sonnet-4"
          onChange={(e) => setCfg('model', e.target.value)}
        />
      </label>
      <label className="dv-as-field">
        <span>Base URL override</span>
        <input
          type="url"
          className="dv-as-input pv"
          value={cfg.api_base ?? ''}
          dir="ltr"
          placeholder="https://api.openai.com/v1"
          aria-label="Base URL override"
          onChange={(e) => setCfg('api_base', e.target.value)}
        />
        <ExposureHint url={cfg.api_base} hasKey={cfg.auth !== 'none' && sendsKey(cfg.api_key_env)} />
      </label>
      <label className="dv-as-field">
        <span>API key env var</span>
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
            { id: 'auto', label: 'Auto (ChatGPT first if signed in)' },
            { id: 'chatgpt', label: 'ChatGPT subscription' },
            { id: 'api_key', label: 'API key env var' },
          ]}
          onChange={(val) => setCfg('auth', val === 'auto' ? '' : val)}
        />
      </label>
    </div>
  )
}
