// One connection, answering three things without being opened: which models it
// brings, where they work, and what to do when it doesn't. Opening it shows
// the switches. The line never changes height, so a check or a switch below
// does not move the rows around it.

import { useId, useMemo, useState } from 'react'
import { ArrowClockwise, CaretDown, CaretRight, DotsThree, HardDrives, Key, PencilSimple, Power, SignIn, Trash, Warning } from '@phosphor-icons/react'
import { HarnessMark } from '../brand-marks.jsx'
import { ModelMark } from '../model-marks.jsx'
import { modelMaker } from '../model-maker.js'
import { prettyModelName } from '../model-display.js'
import PickerMenu from '../PickerMenu.jsx'
import Toggle from '../Toggle.jsx'
import { useAnchoredPicker } from '../use-anchored-picker.js'
import { ChatGPTUsageLink } from '../AppAccounts.jsx'
import {
  ACTION_WORDS,
  MODEL_TYPES,
  appRows,
  claudeIsBestEffort,
  connectionDetail,
  connectionFailure,
  connectionTrouble,
  isChatGpt,
  modelFacts,
  modelGroups,
  modelNames,
  modelsToCome,
  usableApps,
  voiceOnly,
} from './connections.js'

const SEARCH_FROM = 9
const NO_MODELS = { finding: 'Finding its models…', untested: 'Test it to see its models.' }
const VOICE_KINDS = MODEL_TYPES.filter((type) => type.id !== 'chat')

export function ConnectionMark({ kind, size = 22 }) {
  return (
    <span className="mdl-mark" aria-hidden="true">
      {kind === 'chatgpt' ? <ModelMark maker="openai" size={size} /> : <HardDrives size={size} />}
    </span>
  )
}

/**
 * `pending` names the change in flight: `app:<id>`, `model:<id>`, `enabled` or
 * null. On the Voice page (`voice`) the line names the voice models, and Apps
 * have no part in it. `onUse(appId)` starts a chat; null where none can start.
 */
export default function ConnectionRow({
  connection,
  voice = false,
  expanded,
  onToggle,
  apps,
  chatgptSharing,
  pending = null,
  error = null,
  readOnly = false,
  readOnlyNote = null,
  canSignIn = false,
  onUse = null,
  onApp,
  onModelType,
  onAction,
}) {
  const bodyId = useId()
  const menus = useAnchoredPicker('connection')
  const plan = isChatGpt(connection)
  const options = { apps, chatgptSharing }
  const trouble = connectionTrouble(connection, options)
  const failure = connectionFailure(connection)
  const off = connection.enabled === false
  const usable = usableApps(connection, options)
  // The line above already says what is wrong; six Apps repeating it say less.
  const rows = appRows(connection, options).map((row) => failure && row.text === failure.title
    ? { ...row, text: 'Waits until the connection works again', tone: 'quiet' }
    : row)
  const noChat = voiceOnly(connection)
  const fixes = trouble?.action && !readOnly && (trouble.action !== 'signin' || canSignIn)

  const act = (kind) => {
    menus.close()
    onAction(kind)
  }
  const fix = () => {
    if (trouble.action === 'apps') onToggle(true)
    // Trying again is the whole request; only a test asked for by name offers a choice.
    else onAction({ retry: 'again', test: 'retry' }[trouble.action] ?? trouble.action)
  }

  return (
    <li className="mdl-row" data-expanded={expanded || undefined} data-connection={connection.id} data-stg={`connection-${connection.id}`}>
      <div className="mdl-row-head">
        <button type="button" className="mdl-row-toggle" aria-expanded={expanded} aria-controls={expanded ? bodyId : undefined} onClick={() => onToggle()}>
          <ConnectionMark kind={connection.kind} />
          <span className="mdl-row-text">
            <span className="mdl-row-name">
              <strong className="pv">{connection.name}</strong>
              <small className="pv">{connectionDetail(connection)}</small>
              <CaretRight className="mdl-caret" size={11} weight="bold" aria-hidden="true" />
            </span>
            {trouble ? (
              <>
                <span className="mdl-row-line" data-tone={trouble.tone}>
                  {trouble.tone === 'warn' && <Warning size={14} weight="fill" aria-hidden="true" />}
                  <span>{trouble.text}</span>
                </span>
                {trouble.detail && <span className="mdl-row-line" data-tone="quiet"><span>{trouble.detail}</span></span>}
              </>
            ) : voice ? VOICE_KINDS.map((kind) => {
              const names = modelNames(connection, kind.id)
              return names && <span className="mdl-row-line" key={kind.id}><span>{kind.name}: {names}</span></span>
            }) : (
              <>
                <span className="mdl-row-line"><span>{modelNames(connection)}</span></span>
                <span className="mdl-row-line mdl-row-apps" data-tone="quiet">
                  <span>Works in</span>
                  {usable.map((app) => (
                    <span className="mdl-row-app" key={app.id}><HarnessMark harness={app.id} size={14} />{app.name}</span>
                  ))}
                </span>
              </>
            )}
          </span>
        </button>
        <div className="mdl-row-acts">
          {fixes ? (
            <button type="button" className="dv-act" aria-disabled={pending === 'enabled' || undefined} onClick={() => pending !== 'enabled' && fix()}>
              {ACTION_WORDS[trouble.action]}
            </button>
          ) : onUse && usable.length === 1 ? (
            <button type="button" className="dv-act" onClick={() => onUse(usable[0].id)}>Use in {usable[0].name}</button>
          ) : onUse && usable.length > 1 ? (
            <button type="button" className="dv-act" {...menus.trigger('use')}>
              Use in<CaretDown size={12} aria-hidden="true" />
            </button>
          ) : null}
          {!readOnly && (
            <button type="button" className="dv-apps-icon-button" aria-label={`Actions for ${connection.name}`} title="More" {...menus.trigger('actions')} aria-haspopup="menu">
              <DotsThree size={19} weight="bold" />
            </button>
          )}
        </div>
        {menus.isOpen('use') && (
          <PickerMenu
            label="Start a chat in"
            hideSearch
            items={usable.map((app) => ({ id: app.id, name: app.name }))}
            renderIcon={(app) => <HarnessMark harness={app.id} size={16} />}
            onChoose={(id) => {
              menus.close()
              onUse(id)
            }}
            {...menus.menu}
          />
        )}
        {menus.isOpen('actions') && (
          <PickerMenu
            label="Connection actions"
            presentation="actions"
            hideSearch
            items={[
              { id: 'rename', name: 'Rename', icon: PencilSimple },
              { id: 'retry', name: 'Test again', icon: ArrowClockwise },
              ...(plan
                ? canSignIn ? [{ id: 'signin', name: 'Sign in again', icon: SignIn }] : []
                : [{ id: 'key', name: connection.has_key ? 'Replace key' : 'Add a key', icon: Key }]),
              { id: 'enabled', name: off ? 'Turn on' : 'Turn off', icon: Power },
              { id: 'remove', name: 'Remove…', icon: Trash, tone: 'danger' },
            ]}
            renderIcon={({ icon: Icon }) => <Icon size={16} />}
            onChoose={act}
            {...menus.menu}
          />
        )}
      </div>

      {expanded && (
        <div className="mdl-row-body" id={bodyId}>
          {error && <p className="mdl-line-error" role="alert">{error}</p>}
          {off && <p className="mdl-quiet">Chats that use it ask for another model until you turn it on.</p>}
          {readOnly && readOnlyNote && <p className="mdl-quiet">{readOnlyNote}</p>}

          {!voice && !noChat && (
            <section className="mdl-block" aria-label={`Apps that can use ${connection.name}`}>
              <h4>Show in</h4>
              {rows.length === 0 && <p className="mdl-quiet">No App on this machine can use it yet.</p>}
              <ul className="mdl-apps">
                {rows.map((row) => (
                  <li key={row.id}>
                    <HarnessMark harness={row.id} size={18} />
                    <span className="mdl-app-name">
                      <span>{row.name}</span>
                      {/* A working App needs no word for it: the switch is on. */}
                      {row.tone !== 'ok' && <small data-tone={row.tone}>{row.text}</small>}
                      {row.id === 'claude' && claudeIsBestEffort(connection) && (
                        <small>Anthropic doesn&apos;t support other models in Claude Code, so some things may not work.</small>
                      )}
                    </span>
                    <Toggle
                      variant="inline"
                      checked={row.enabled}
                      disabled={readOnly || off || (!row.enabled && !row.canTurnOn)}
                      pending={pending === `app:${row.id}`}
                      label={`Use ${connection.name} in ${row.name}`}
                      onChange={() => onApp(row.id, !row.enabled)}
                    />
                  </li>
                ))}
              </ul>
              {plan && (
                <p className="mdl-quiet">
                  Use counts as RMA in ChatGPT, against your plan&apos;s normal limits. <ChatGPTUsageLink className="mdl-link" />
                </p>
              )}
            </section>
          )}

          <ConnectionModels connection={connection} readOnly={readOnly || plan} pending={pending} onModelType={onModelType} />
        </div>
      )}
    </li>
  )
}

function ConnectionModels({ connection, readOnly, pending, onModelType }) {
  const [query, setQuery] = useState('')
  // What each model is for is worked out from its name. Correcting that is
  // rare, so its menus stay away until asked for.
  const [sorting, setSorting] = useState(false)
  const menus = useAnchoredPicker('model-type')
  const models = connection.models ?? []
  const groups = useMemo(() => modelGroups(models, query), [models, query])
  const long = models.length >= SEARCH_FROM
  return (
    <section className="mdl-block" aria-label={`Models on ${connection.name}`}>
      <div className="mdl-block-head">
        <h4>Models</h4>
        {long && (
          <input
            type="search"
            className="mdl-search"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder={`Search ${models.length} models`}
            aria-label={`Search models on ${connection.name}`}
            autoComplete="off"
            spellCheck={false}
          />
        )}
      </div>
      {groups.length === 0 && (
        <p className="mdl-quiet">{models.length ? `No model matches "${query.trim()}".` : NO_MODELS[modelsToCome(connection)] ?? 'No models were found.'}</p>
      )}
      <div className="mdl-models" data-long={long || undefined} tabIndex={long ? 0 : undefined} role={long ? 'group' : undefined} aria-label={long ? 'Model list' : undefined}>
        {groups.map((group) => (
          <div key={group.id}>
            {groups.length > 1 && <h5>{group.heading}</h5>}
            <ul>
              {group.models.map((model) => {
                const key = `type:${model.id}`
                const maker = modelMaker(null, model.id, model.name)
                const facts = modelFacts(model)
                const type = MODEL_TYPES.find((entry) => entry.id === (model.type ?? 'chat'))
                return (
                  <li key={model.id}>
                    <span className="mdl-model-mark" aria-hidden="true">{maker && <ModelMark maker={maker} size={15} />}</span>
                    <span className="mdl-model-name">{prettyModelName(model.name || model.id)}</span>
                    {!sorting && facts && <small className="mdl-model-facts">{facts}</small>}
                    {sorting && (
                      <button
                        type="button"
                        className="mdl-type"
                        aria-label={`${model.name || model.id} is for: ${type?.name}`}
                        aria-disabled={pending === `model:${model.id}` || undefined}
                        {...menus.trigger(key)}
                      >
                        {type?.name}
                        <CaretDown size={11} aria-hidden="true" />
                      </button>
                    )}
                    {menus.isOpen(key) && (
                      <PickerMenu
                        label="This model is for"
                        hideSearch
                        items={MODEL_TYPES}
                        selectedId={type?.id}
                        onChoose={(next) => {
                          menus.close()
                          if (next !== type?.id) onModelType(model.id, next)
                        }}
                        {...menus.menu}
                      />
                    )}
                  </li>
                )
              })}
            </ul>
          </div>
        ))}
      </div>
      {!readOnly && models.length > 0 && (
        <button type="button" className="mdl-text-button mdl-sort" aria-pressed={sorting} onClick={() => setSorting((on) => !on)}>
          {sorting ? 'Done' : 'Is a model in the wrong place?'}
        </button>
      )}
    </section>
  )
}
