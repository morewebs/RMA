// Which model writes down what you say, and which one reads aloud.

import { useCallback, useEffect, useRef, useState } from 'react'
import { CaretDown, Warning } from '@phosphor-icons/react'
import PickerMenu from '../PickerMenu.jsx'
import { useAnchoredPicker } from '../use-anchored-picker.js'
import { errorCopy } from '../error-copy.js'
import { newRequestId } from '../api/daemon.js'
import { displayName } from '../plugin-runtime.js'
import { readChoiceId, voiceChoices } from './connections.js'
import { moveWords } from './voice.js'

const KINDS = [
  { id: 'speech_to_text', name: 'Speech to text', detail: 'For Dictation and other plugins.' },
  { id: 'text_to_speech', name: 'Text to speech', detail: 'For plugins that read aloud.' },
]
const NOT_SET = 'not-set'

/**
 * `canMove` is true on the computer the servers belong to: only there can a
 * voice server leave a plugin's own settings. `onMoved` runs after one did.
 * `declined` are the plugins whose offer was turned down while this is open.
 */
export default function VoiceDefaults({ api, connections, plugins = null, onConnect = null, canMove = false, onMoved = null, declined = [], onDecline = null }) {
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
        detail={plugin ? null : kind.detail}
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
              Add a voice server
            </button>
          )}
        />
      </DefaultRow>
    )
  }

  // Only a plugin with a choice of its own has a row here.
  const pluginRows = Object.entries(defaults?.plugins ?? {}).flatMap(([plugin, choices]) =>
    KINDS.filter((kind) => choices?.[kind.id]).map((kind) => voiceRow(kind, plugin)))

  return (
    <div className="mdl-defaults">
      <div className="mdl-default-list mdl-card">
        {KINDS.map((kind) => voiceRow(kind))}
        {pluginRows}
      </div>
      {error && (
        <div className="mdl-notice" data-tone="warn" role="alert">
          <p>{error}</p>
          <button type="button" className="dv-act" onClick={() => setRevision((n) => n + 1)}>Try again</button>
        </div>
      )}
      {/* Last, so arriving late moves nothing already on screen. */}
      {canMove && <VoiceMoves api={api} plugins={plugins} onMoved={onMoved} declined={declined} onDecline={onDecline} />}
    </div>
  )
}

/** The offer to move the server Dictation kept for itself. Nothing moves without the click. */
function VoiceMoves({ api, plugins, onMoved, declined, onDecline }) {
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
      {offers.filter((offer) => !declined.includes(offer.plugin)).map((offer) => {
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
              <button type="button" className="dv-act" disabled={moving !== null} onClick={() => onDecline?.(offer.plugin)}>Not now</button>
              <button type="button" className="dv-act dv-apps-primary" aria-busy={moving === offer.plugin || undefined} disabled={moving !== null} onClick={() => move(offer)}>Move</button>
            </div>
          </div>
        )
      })}
    </>
  )
}

function DefaultRow({ id, label, detail = null, value, source = null, warn = false, disabled = false, busy = false, menus, children }) {
  return (
    <div className="mdl-default">
      <span className="mdl-default-name">{label}{detail && <small>{detail}</small>}</span>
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
