// One ChatGPT plan or server, on a page of its own: what is wrong with it if
// anything is, its models, the Apps that list it, and what can be done to it.

import { useEffect, useMemo, useRef, useState } from 'react'
import { ArrowClockwise, CaretDown, CaretLeft, Check, Warning } from '@phosphor-icons/react'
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
  actionWords,
  MODEL_TYPES,
  appRows,
  claudeIsBestEffort,
  connectionDetail,
  connectionFailure,
  connectionTrouble,
  isChatGpt,
  modelFacts,
  modelGroups,
  voiceOnly,
} from './connections.js'

const SEARCH_FROM = 9

/**
 * `testing` is a test's { text, done }, or null. `pending` names the
 * change in flight: `app:<id>`, `model:<id>`, `enabled` or null.
 * `onTest(model)` tests it, on that model or its usual one.
 */
export default function ConnectionPage({
  connection,
  headingRef,
  apps,
  chatgptSharing,
  testing = null,
  pending = null,
  error = null,
  readOnlyNote = null,
  canSignIn = false,
  signInReason = null,
  onBack,
  onStart = null,
  onTest,
  onApp,
  onModelType,
  onAction,
}) {
  const menus = useAnchoredPicker('connection')
  const plan = isChatGpt(connection)
  const readOnly = Boolean(readOnlyNote)
  const options = { apps, chatgptSharing }
  const trouble = connectionTrouble(connection, options)
  const failure = connectionFailure(connection)
  const off = connection.enabled === false
  // The notice already says what is wrong; six Apps repeating it say less.
  const rows = appRows(connection, options).map((row) => failure && row.text === failure.title ? { ...row, text: null } : row)
  const chat = (connection.models ?? []).filter((model) => (model.type ?? 'chat') === 'chat')
  const byModel = trouble?.action === 'model' && chat.length > 1
  const fixes = trouble?.action && trouble.action !== 'apps' && !readOnly && (trouble.action !== 'signin' || canSignIn)
  const fix = () => {
    if (testing) return
    if (['retry', 'test', 'model'].includes(trouble.action)) onTest()
    else onAction(trouble.action)
  }

  // The notice and its button go together once the fix worked.
  const troubled = Boolean(trouble)
  const wasTroubled = useRef(troubled)
  useEffect(() => {
    if (wasTroubled.current && !troubled && document.activeElement === document.body) headingRef?.current?.focus({ preventScroll: true })
    wasTroubled.current = troubled
  }, [troubled, headingRef])
  const detail = trouble?.action === 'signin' && !canSignIn && !readOnly ? signInReason ?? trouble.detail : trouble?.detail
  // What failed may have been pressed further down the page.
  const errorRef = useRef(null)
  useEffect(() => {
    if (error) errorRef.current?.scrollIntoView({ block: 'nearest' })
  }, [error])

  return (
    <div className="mdl-one">
      <button type="button" className="mdl-back-link" onClick={onBack}><CaretLeft size={13} weight="bold" aria-hidden="true" />All models</button>
      <header className="mdl-one-head">
        <div>
          <h3 className="pv" ref={headingRef} tabIndex={-1}>{connection.name}</h3>
          {/* A working source's test speaks in this line, so nothing below it moves. */}
          <p className={`mdl-quiet${testing && !trouble ? '' : ' pv'}`} role="status">
            {testing && !trouble ? <TestLine testing={testing} /> : connectionDetail(connection)}
          </p>
        </div>
        {!trouble && (
          <div className="mdl-one-start">
            {!readOnly && <button type="button" className="dv-act" title="Sends up to two short test messages" aria-disabled={Boolean(testing && !testing.done) || undefined} onClick={() => { if (!testing || testing.done) onTest() }}>Test</button>}
            {onStart && <button type="button" className="dv-act dv-apps-primary" onClick={onStart}>New chat</button>}
          </div>
        )}
      </header>

      {error && <p className="mdl-line-error" role="alert" ref={errorRef}>{error}</p>}
      {readOnlyNote && <p className="mdl-quiet">{readOnlyNote}</p>}
      {trouble && (
        <div className="mdl-notice" data-tone={testing ? undefined : trouble.tone} role="status">
          <p>
            <strong>
              {testing ? <TestLine testing={testing} /> : (
                <>
                  {trouble.tone === 'warn' && <Warning size={14} weight="fill" aria-hidden="true" />}
                  {trouble.text}
                </>
              )}
            </strong>
            {!testing && detail && <span>{detail}</span>}
          </p>
          {fixes && (byModel && !testing ? (
            <button type="button" className="dv-act" {...menus.trigger('test-model')}>{ACTION_WORDS.model}<CaretDown size={12} aria-hidden="true" /></button>
          ) : (
            <button type="button" className="dv-act" aria-disabled={Boolean(testing) || pending === 'enabled' || undefined} onClick={fix}>
              {trouble.action === 'model' ? byModel ? ACTION_WORDS.model : ACTION_WORDS.retry : actionWords(trouble.action, connection)}
            </button>
          ))}
        </div>
      )}
      {menus.isOpen('test-model') && (
        <PickerMenu
          label="Model"
          searchPlaceholder="Search models"
          items={chat.map((model) => ({ id: model.id, name: model.name || model.id }))}
          onChoose={(id) => { menus.close(); onTest(id) }}
          {...menus.menu}
        />
      )}

      {connection.models?.length > 0 && (
        <Models connection={connection} readOnly={readOnly || plan} pending={pending} onModelType={onModelType} />
      )}

      {!voiceOnly(connection) && rows.length > 0 && (
        <section className="mdl-block" aria-label={`Apps that list ${connection.name}`}>
          <div className="mdl-side"><h4>Show in the model menu of</h4></div>
          <ul className="mdl-apps mdl-card">
            {rows.map((row) => (
              <li key={row.id}>
                <HarnessMark harness={row.id} size={18} />
                <span className="mdl-app-name">
                  <span>{row.name}</span>
                  {/* A working App needs no word for it, and an untested one can simply be tried. */}
                  {(row.tone === 'warn' || !row.canTurnOn) && row.text && <small data-tone={row.tone}>{row.text}</small>}
                  {row.id === 'claude' && claudeIsBestEffort(connection) && (
                    <small>Made for Claude models, so some things may not work.</small>
                  )}
                </span>
                <Toggle
                  variant="inline"
                  checked={row.enabled}
                  disabled={readOnly || off || (!row.enabled && !row.canTurnOn)}
                  pending={pending === `app:${row.id}`}
                  label={`Show ${connection.name} in ${row.name}`}
                  onChange={() => onApp(row.id, !row.enabled)}
                />
              </li>
            ))}
          </ul>
          {plan && (
            <p className="mdl-quiet mdl-beside">
              Use counts as RMA in ChatGPT, against your plan&apos;s normal limits. <ChatGPTUsageLink className="mdl-link" />
            </p>
          )}
        </section>
      )}

      {!readOnly && (
        <div className="mdl-one-acts">
          <button type="button" className="dv-act" onClick={() => onAction('rename')}>Rename</button>
          {!plan && <button type="button" className="dv-act" onClick={() => onAction('key')}>{connection.has_key ? 'Replace key' : 'Add a key'}</button>}
          {plan && canSignIn && trouble?.action !== 'signin' && <button type="button" className="dv-act" onClick={() => onAction('signin')}>Sign in again</button>}
          <button type="button" className="dv-act" aria-disabled={pending === 'enabled' || undefined} onClick={() => onAction('enabled')}>{off ? 'Turn on' : 'Turn off'}</button>
          <button type="button" className="dv-act mdl-remove" onClick={() => onAction('remove')}>Remove</button>
        </div>
      )}
    </div>
  )
}

function TestLine({ testing }) {
  return (
    <>
      {testing.done ? <Check size={14} weight="bold" aria-hidden="true" /> : <ArrowClockwise size={14} className="dv-spin" aria-hidden="true" />}
      {testing.text}
    </>
  )
}

function Models({ connection, readOnly, pending, onModelType }) {
  const [query, setQuery] = useState('')
  // What each model is for is worked out from its name. Correcting that is
  // rare, so its menus stay away until asked for.
  const [sorting, setSorting] = useState(false)
  const menus = useAnchoredPicker('model-type')
  const models = connection.models
  const groups = useMemo(() => modelGroups(models, query), [models, query])
  const long = models.length >= SEARCH_FROM
  return (
    <section className="mdl-block" aria-label={`Models on ${connection.name}`}>
      <div className="mdl-side"><h4>{models.length === 1 ? '1 model' : `${models.length} models`}</h4></div>
      <div className="mdl-card mdl-models-card">
        {long && (
          <input
            type="search"
            className="mdl-search"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder="Search models"
            aria-label={`Search models on ${connection.name}`}
            autoComplete="off"
            spellCheck={false}
          />
        )}
        {groups.length === 0 && <p className="mdl-quiet">No model matches &quot;{query.trim()}&quot;.</p>}
        <div className="mdl-models" data-long={long || undefined} tabIndex={long ? 0 : undefined} role={long ? 'group' : undefined} aria-label={long ? 'Model list' : undefined}>
          {groups.map((group) => (
            <div key={group.id}>
              {(groups.length > 1 || group.id !== 'chat') && <h5>{group.heading}</h5>}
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
        {!readOnly && (
          <button type="button" className="mdl-text-button mdl-sort" aria-pressed={sorting} onClick={() => setSorting((on) => !on)}>
            {sorting ? 'Done' : 'Change what a model is for'}
          </button>
        )}
      </div>
    </section>
  )
}
