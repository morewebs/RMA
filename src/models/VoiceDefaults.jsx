// What RMA uses when nobody picks: a voice model for each job, and, folded
// away, where new chats of each App start.

import { useCallback, useEffect, useRef, useState } from 'react'
import { CaretDown, CaretRight, Warning } from '@phosphor-icons/react'
import { HarnessMark } from '../brand-marks.jsx'
import PickerMenu from '../PickerMenu.jsx'
import { useAnchoredPicker } from '../use-anchored-picker.js'
import { errorCopy } from '../error-copy.js'
import { newRequestId } from '../api/daemon.js'
import { displayName } from '../plugin-runtime.js'
import { appRows, readChoiceId, startChoices, voiceChoices } from './connections.js'
import { moveWords } from './voice.js'

const KINDS = [
  { id: 'speech_to_text', name: 'Speech to text' },
  { id: 'text_to_speech', name: 'Text to speech' },
]
const NOT_SET = 'not-set'

/**
 * `canMove` is true on the computer the servers belong to: only there can a
 * voice server leave a plugin's own settings. `onMoved` runs after one did.
 */
export default function VoiceDefaults({ api, connections, apps, plugins = null, onConnect = null, onStart, canMove = false, onMoved = null }) {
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
      {/* Last, so arriving late moves nothing already on screen. */}
      {canMove && <VoiceMoves api={api} plugins={plugins} onMoved={onMoved} />}
    </section>
  )
}

/** The offer to move the server Dictation kept for itself. Nothing moves without the click. */
function VoiceMoves({ api, plugins, onMoved }) {
  const [offers, setOffers] = useState([])
  const [moving, setMoving] = useState(null)
  const [moved, setMoved] = useState(null)
  const [error, setError] = useState(null)
  const doneRef = useRef(null)
  // One move, one id: pressing again after a lost answer adds no second server.
  const request = useRef(null)

  useEffect(() => {
    const controller = new AbortController()
    // An RMA without this offer has nothing to say about it.
    api.voiceMoves({ signal: controller.signal }).then((answer) => {
      if (!controller.signal.aborted) setOffers(answer?.offers ?? [])
    }).catch(() => {})
    return () => controller.abort()
  }, [api])

  // The pressed button is gone, so the result takes the keyboard.
  useEffect(() => {
    if (moved) doneRef.current?.focus({ preventScroll: true })
  }, [moved])

  const words = (offer) => {
    const plugin = plugins?.installed?.find((entry) => entry.id === offer.plugin)
    return moveWords(offer, displayName(plugin ?? { name: offer.plugin.split('@')[0] }))
  }
  const drop = (offer) => setOffers((list) => list.filter((entry) => entry !== offer))

  const move = async (offer) => {
    if (moving) return
    setMoving(offer.plugin)
    setError(null)
    if (request.current?.plugin !== offer.plugin) request.current = { plugin: offer.plugin, id: newRequestId() }
    try {
      await api.moveVoiceServer(offer.plugin, { requestId: request.current.id })
      setMoved(words(offer).done)
      drop(offer)
      onMoved?.()
    } catch (err) {
      setError({ plugin: offer.plugin, text: errorCopy(err) })
    } finally {
      setMoving(null)
    }
  }

  return (
    <>
      {moved && <p className="mdl-notice" role="status" tabIndex={-1} ref={doneRef}>{moved}</p>}
      {offers.map((offer) => {
        const { title, detail } = words(offer)
        const failed = error?.plugin === offer.plugin ? error.text : null
        return (
          <div key={offer.plugin} className="mdl-notice" role="group" aria-label={title}>
            <p>
              <strong>{title}</strong>
              <span className="pv">{detail}</span>
              {failed && <span className="mdl-line-error" role="alert">{failed}</span>}
            </p>
            <div className="mdl-notice-acts">
              <button type="button" className="dv-act" disabled={moving !== null} onClick={() => drop(offer)}>Not now</button>
              <button type="button" className="dv-act dv-apps-primary" aria-busy={moving === offer.plugin || undefined} disabled={moving !== null} onClick={() => move(offer)}>Move</button>
            </div>
          </div>
        )
      })}
    </>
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
