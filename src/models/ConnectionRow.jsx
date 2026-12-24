// One connection: a line that says what it is and how much works, opening to
// its Apps and models. The line never changes height, so a check or a switch
// below does not move the rows around it.

import { useId, useMemo, useState } from 'react'
import { ArrowClockwise, CaretDown, CaretRight, DotsThree, HardDrives, Key, PencilSimple, Power, SignIn, Trash, Warning } from '@phosphor-icons/react'
import { HarnessMark } from '../brand-marks.jsx'
import { ModelMark } from '../model-marks.jsx'
import { modelMaker } from '../model-maker.js'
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
  connectionSummary,
  isChatGpt,
  modelFacts,
  modelGroups,
  modelsToCome,
  voiceOnly,
} from './connections.js'

const SEARCH_FROM = 9
const NO_MODELS = { finding: 'Finding its models…', untested: 'Test this connection to list its models.' }

export function ConnectionMark({ kind, size = 20 }) {
  return (
    <span className="mdl-mark" aria-hidden="true">
      {kind === 'chatgpt' ? <ModelMark maker="openai" size={size} /> : <HardDrives size={size} />}
    </span>
  )
}

/** `pending` names the change in flight: `app:<id>`, `model:<id>`, `enabled` or null. */
export default function ConnectionRow({
  connection,
  expanded,
  onToggle,
  apps,
  chatgptSharing,
  pending = null,
  error = null,
  readOnly = false,
  readOnlyNote = null,
  canSignIn = false,
  canTest = true,
  onApp,
  onModelType,
  onAction,
}) {
  const bodyId = useId()
  const menus = useAnchoredPicker('connection')
  const plan = isChatGpt(connection)
  const options = { apps, chatgptSharing }
  const summary = connectionSummary(connection, options)
  const failure = connectionFailure(connection)
  const off = connection.enabled === false
  // The notice above already says what is wrong; six Apps repeating it say less.
  const rows = appRows(connection, options).map((row) => failure && row.text === failure.title
    ? { ...row, text: 'Waits until the connection passes its test', tone: 'quiet' }
    : row)
  const voice = voiceOnly(connection)
  const fixable = failure && (failure.action === 'signin' ? canSignIn : canTest)

  const act = (kind) => {
    menus.close()
    onAction(kind)
  }

  return (
    <li className="mdl-row" data-expanded={expanded || undefined} data-connection={connection.id}>
      <div className="mdl-row-head">
        <button type="button" className="mdl-row-toggle" aria-expanded={expanded} aria-controls={expanded ? bodyId : undefined} onClick={onToggle}>
          <CaretRight className="mdl-caret" size={12} aria-hidden="true" />
          <ConnectionMark kind={connection.kind} />
          <span className="mdl-row-name">
            <span className="pv">{connection.name}</span>
            <small className="pv">{connectionDetail(connection)}</small>
          </span>
          <span className="mdl-row-summary" data-tone={summary.tone}>
            {summary.tone === 'warn' && <Warning size={14} weight="fill" aria-hidden="true" />}
            {summary.text}
          </span>
        </button>
        {!readOnly && (
          <button type="button" className="dv-apps-icon-button" aria-label={`Actions for ${connection.name}`} title="Connection actions" {...menus.trigger('actions')} aria-haspopup="menu">
            <DotsThree size={19} weight="bold" />
          </button>
        )}
        {menus.isOpen('actions') && (
          <PickerMenu
            label="Connection actions"
            presentation="actions"
            hideSearch
            items={[
              { id: 'rename', name: 'Rename', icon: PencilSimple },
              ...(canTest ? [{ id: 'retry', name: 'Test again', icon: ArrowClockwise }] : []),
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
          {off && (
            <div className="mdl-notice">
              <p>Off. No App can use it, and chats that did will ask for another model.</p>
              {!readOnly && <button type="button" className="dv-act" aria-disabled={pending === 'enabled' || undefined} onClick={() => pending !== 'enabled' && onAction('enabled')}>Turn on</button>}
            </div>
          )}
          {!off && failure && (
            <div className="mdl-notice" data-tone="warn">
              <p><strong>{failure.title}</strong>{failure.detail && <span>{failure.detail}</span>}</p>
              {!readOnly && fixable && <button type="button" className="dv-act dv-apps-primary" onClick={() => onAction(failure.action)}>{ACTION_WORDS[failure.action]}</button>}
            </div>
          )}

          <section className="mdl-block" aria-label={`Apps that can use ${connection.name}`}>
            <h4>Apps</h4>
            {voice ? <p className="mdl-quiet">Its models are for voice, so Apps don&apos;t list them. Choose them under Defaults.</p>
              : rows.length === 0 && <p className="mdl-quiet">No App on this machine can use it yet.</p>}
            <ul className="mdl-apps">
              {!voice && rows.map((row) => (
                <li key={row.id}>
                  <HarnessMark harness={row.id} size={18} />
                  <span className="mdl-app-name">
                    <span>{row.name}</span>
                    <small data-tone={row.tone}>{row.text}</small>
                    {row.id === 'claude' && claudeIsBestEffort(connection) && (
                      <small>Best effort: Anthropic doesn&apos;t support other models in Claude Code.</small>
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
                Use in every App counts as RMA in ChatGPT, against your plan&apos;s normal limits. <ChatGPTUsageLink className="mdl-link" />
              </p>
            )}
            {readOnly && readOnlyNote && <p className="mdl-quiet">{readOnlyNote}</p>}
          </section>

          <ConnectionModels connection={connection} readOnly={readOnly || plan} pending={pending} onModelType={onModelType} onTest={!readOnly && canTest ? () => onAction('retry') : null} />
        </div>
      )}
    </li>
  )
}

function ConnectionModels({ connection, readOnly, pending, onModelType, onTest }) {
  const [query, setQuery] = useState('')
  const menus = useAnchoredPicker('model-type')
  const models = connection.models ?? []
  const groups = useMemo(() => modelGroups(models, query), [models, query])
  return (
    <section className="mdl-block" aria-label={`Models on ${connection.name}`}>
      <div className="mdl-block-head">
        <h4>Models</h4>
        {models.length >= SEARCH_FROM && (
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
      {onTest && modelsToCome(connection) === 'untested' && (
        <button type="button" className="dv-act" onClick={onTest}>Test</button>
      )}
      <div className="mdl-models" data-long={models.length >= SEARCH_FROM || undefined} tabIndex={models.length >= SEARCH_FROM ? 0 : undefined} role={models.length >= SEARCH_FROM ? 'group' : undefined} aria-label={models.length >= SEARCH_FROM ? 'Model list' : undefined}>
        {groups.map((group) => (
          <div key={group.id}>
            {groups.length > 1 && <h5>{group.heading}</h5>}
            <ul>
              {group.models.map((model) => {
                const key = `type:${model.id}`
                const maker = modelMaker(null, model.id, model.name)
                const facts = modelFacts(model)
                return (
                  <li key={model.id}>
                    <span className="mdl-model-mark" aria-hidden="true">{maker && <ModelMark maker={maker} size={15} />}</span>
                    <span className="mdl-app-name">
                      <span>{model.name || model.id}</span>
                      {facts && <small>{facts}</small>}
                    </span>
                    {readOnly ? null : (
                      <button
                        type="button"
                        className="mdl-type"
                        aria-label={`Type of ${model.name || model.id}: ${MODEL_TYPES.find((type) => type.id === (model.type ?? 'chat'))?.name}`}
                        aria-disabled={pending === `model:${model.id}` || undefined}
                        {...menus.trigger(key)}
                      >
                        {MODEL_TYPES.find((type) => type.id === (model.type ?? 'chat'))?.name}
                        <CaretDown size={11} aria-hidden="true" />
                      </button>
                    )}
                    {menus.isOpen(key) && (
                      <PickerMenu
                        label="Model type"
                        hideSearch
                        items={MODEL_TYPES}
                        selectedId={model.type ?? 'chat'}
                        onChoose={(type) => {
                          menus.close()
                          if (type !== (model.type ?? 'chat')) onModelType(model.id, type)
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
    </section>
  )
}
