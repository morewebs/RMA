// What RMA uses when nobody picks: a voice model for each job, and, folded
// away, where new chats of each App start.

import { useCallback, useEffect, useState } from 'react'
import { CaretDown, CaretRight, Warning } from '@phosphor-icons/react'
import { HarnessMark } from '../brand-marks.jsx'
import PickerMenu from '../PickerMenu.jsx'
import { useAnchoredPicker } from '../use-anchored-picker.js'
import { errorCopy } from '../error-copy.js'
import { appRows, readChoiceId, startChoices, voiceChoices } from './connections.js'

const KINDS = [
  { id: 'speech_to_text', name: 'Speech to text' },
  { id: 'text_to_speech', name: 'Text to speech' },
]
const NOT_SET = 'not-set'

export default function VoiceDefaults({ api, connections, apps, plugins = null, onConnect = null, onStart }) {
  const menus = useAnchoredPicker('model-default')
  const [defaults, setDefaults] = useState(null)
  const [error, setError] = useState(null)
  const [saving, setSaving] = useState(null)
  const [revision, setRevision] = useState(0)

  // The list is read again with the connections: removing one can clear a
  // default that pointed at it.
  useEffect(() => {
    const controller = new AbortController()
    api.modelDefaults({ signal: controller.signal }).then((answer) => {
      if (controller.signal.aborted) return
      setDefaults(answer ?? {})
      setError(null)
    }).catch((err) => {
      if (!controller.signal.aborted) setError(errorCopy(err))
    })
    return () => controller.abort()
  }, [api, connections, revision])

  const choose = useCallback(async (key, change) => {
    if (saving) return
    setSaving(key)
    setError(null)
    try {
      await change()
      setRevision((n) => n + 1)
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setSaving(null)
    }
  }, [saving])

  const voiceRow = (kind, plugin = null) => {
    const key = plugin ? `${plugin}:${kind.id}` : kind.id
    const choice = plugin ? defaults?.plugins?.[plugin]?.[kind.id] : defaults?.[kind.id]
    const { rows, selected } = voiceChoices(connections, kind.id, choice ?? null)
    const pluginName = plugin ? plugins?.installed?.find((entry) => entry.id === plugin)?.name ?? plugin : null
    const label = plugin ? `${pluginName}: ${kind.name.toLowerCase()}` : kind.name
    const value = !defaults ? (error ? 'Not known' : 'Loading…') : selected ? selected.name : 'Not set'
    return (
      <DefaultRow
        key={key}
        id={key}
        label={label}
        value={value}
        source={defaults ? selected?.detail : null}
        warn={Boolean(selected?.disabled)}
        disabled={!defaults}
        busy={saving === key}
        menus={menus}
      >
        <PickerMenu
          label="Model"
          hideSearch={rows.length < 8}
          items={[
            { id: NOT_SET, name: plugin ? 'Use the default' : 'Not set' },
            ...rows,
          ]}
          selectedId={selected?.id ?? NOT_SET}
          onChoose={(id) => {
            menus.close()
            void choose(key, () => api.setModelDefault(kind.id, id === NOT_SET ? null : readChoiceId(id), { plugin }))
          }}
          {...menus.menu}
          footer={onConnect && (
            <button type="button" onClick={() => { menus.close(); onConnect() }}>
              {rows.length ? 'Connect models' : 'Connect a server with voice models'}
            </button>
          )}
        />
      </DefaultRow>
    )
  }

  // Only a plugin with a choice of its own has a row here.
  const pluginRows = Object.entries(defaults?.plugins ?? {}).flatMap(([plugin, choices]) =>
    KINDS.filter((kind) => choices?.[kind.id]).map((kind) => voiceRow(kind, plugin)))

  const startRows = startApps(connections, apps)

  return (
    <section className="mdl-defaults" aria-label="Defaults">
      <h3>Defaults</h3>
      <div className="mdl-default-list">
        {KINDS.map((kind) => voiceRow(kind))}
        {pluginRows}
      </div>
      {/* A one-time offer about a voice default ("Move your Dictation server to
          Models") belongs here, as a .mdl-notice under the rows it changes. */}
      {error && (
        <div className="mdl-notice" data-tone="warn" role="alert">
          <p>{error}</p>
          <button type="button" className="dv-act" onClick={() => setRevision((n) => n + 1)}>Try again</button>
        </div>
      )}
      {startRows.length > 0 && (
        <details className="dv-install-more">
          <summary><CaretRight size={12} aria-hidden="true" />Where new chats start</summary>
          <div className="mdl-default-list">
            {startRows.map((app) => {
              const key = `start:${app.id}`
              const { rows, selected } = startChoices(connections, app.id, app.name)
              return (
                <DefaultRow
                  key={key}
                  id={key}
                  label={app.name}
                  mark={<HarnessMark harness={app.id} size={16} />}
                  value={selected.name}
                  source={selected.detail}
                  warn={Boolean(selected.detail)}
                  busy={saving === key}
                  menus={menus}
                >
                  <PickerMenu
                    label="Model source"
                    hideSearch={rows.length < 8}
                    items={rows}
                    selectedId={selected.id}
                    onChoose={(id) => {
                      menus.close()
                      if (id !== selected.id) void choose(key, () => onStart(app.id, id === 'app' ? null : id, selected.id))
                    }}
                    {...menus.menu}
                  />
                </DefaultRow>
              )
            })}
          </div>
        </details>
      )}
    </section>
  )
}

/** The Apps with something to choose between: their own models and a server. */
function startApps(connections, apps) {
  const seen = new Map()
  for (const connection of connections ?? []) {
    for (const row of appRows(connection, { apps })) seen.set(row.id, row)
  }
  return [...seen.values()].filter((row) => startChoices(connections, row.id, row.name).rows.length > 1)
}

function DefaultRow({ id, label, mark = null, value, source = null, warn = false, disabled = false, busy = false, menus, children }) {
  return (
    <div className="mdl-default">
      <span className="mdl-default-name">{mark}{label}</span>
      <button
        type="button"
        className="dv-select mdl-default-value"
        aria-label={`${label}: ${[value, source].filter(Boolean).join(', ')}`}
        aria-busy={busy || undefined}
        disabled={disabled}
        {...menus.trigger(id)}
      >
        {warn && <Warning size={14} weight="fill" aria-hidden="true" />}
        <span>{value}{source && <small> · {source}</small>}</span>
        <CaretDown size={12} aria-hidden="true" />
      </button>
      {menus.isOpen(id) && children}
    </div>
  )
}
