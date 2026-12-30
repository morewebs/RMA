// One ChatGPT plan or server, on a page of its own: what is wrong with it if
// anything is, its models, the Apps that list it, and what can be done to it.

import { useEffect, useMemo, useRef, useState } from 'react'
import { ArrowClockwise, CaretLeft, Check, DotsThree, Warning } from '@phosphor-icons/react'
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
  modelTestResult,
  voiceOnly,
} from './connections.js'

const SEARCH_FROM = 9

/**
 * `testing` is the whole connection's test, { text, done }, or null, and
 * `modelTests` what each tested model said, by model id. `pending` names the
 * change in flight: `app:<id>`, `model:<id>`, `enabled` or null.
 * `onTest(model)` tests that model, or the connection when none is given.
 */
export default function ConnectionPage({
  connection,
  headingRef,
  apps,
  chatgptSharing,
  testing = null,
  modelTests = {},
  pending = null,
  error = null,
  readOnlyNote = null,
  canSignIn = false,
  signInReason = null,
  backLabel = 'All models',
  onBack,
  onStart = null,
  onTest,
  onApp,
  onModelType,
  onAction,
}) {
  const plan = isChatGpt(connection)
  const readOnly = Boolean(readOnlyNote)
  const options = { apps, chatgptSharing }
  const trouble = connectionTrouble(connection, options)
  const failure = connectionFailure(connection)
  const off = connection.enabled === false
  // The notice already says what is wrong; six Apps repeating it say less.
  const rows = appRows(connection, options).map((row) => failure && row.text === failure.title ? { ...row, text: null } : row)
  const chat = (connection.models ?? []).filter((model) => (model.type ?? 'chat') === 'chat')
  // Each model has a Test of its own below, which is how another is chosen.
  const byModel = trouble?.action === 'model' && chat.length > 1
  const fixes = trouble?.action && trouble.action !== 'apps' && !byModel && !readOnly && (trouble.action !== 'signin' || canSignIn)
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
      <button type="button" className="mdl-back-link" onClick={onBack}><CaretLeft size={13} weight="bold" aria-hidden="true" />{backLabel}</button>
      <header className="mdl-one-head">
        <div>
          <h3 className="pv" ref={headingRef} tabIndex={-1}>{connection.name}</h3>
          {/* A working source's test speaks in this line, so nothing below it moves. */}
          <p className={`mdl-quiet${testing && !trouble ? '' : ' pv'}`} role="status">
            {testing && !trouble ? <TestLine testing={testing} /> : connectionDetail(connection)}
          </p>
        </div>
        {!trouble && onStart && (
          <div className="mdl-one-start">
            <button type="button" className="dv-act dv-apps-primary" onClick={onStart}>New chat</button>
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
            {!testing && byModel && !readOnly && <span>Test another model below.</span>}
          </p>
          {fixes && (
            <button type="button" className="dv-act" aria-disabled={Boolean(testing) || pending === 'enabled' || undefined} onClick={fix}>
              {trouble.action === 'model' ? ACTION_WORDS.retry : actionWords(trouble.action, connection)}
            </button>
          )}
        </div>
      )}

      {connection.models?.length > 0 && (
        <Models
          connection={connection}
          tests={modelTests}
          refreshing={Boolean(testing && !testing.done)}
          pending={pending}
          onTest={readOnly || off ? null : onTest}
          onRefresh={readOnly || off || plan ? null : () => onTest()}
          onModelType={readOnly || plan ? null : onModelType}
        />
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

// Each model is tested on its own row, and what the test said stays there.
function Models({ connection, tests, refreshing, pending, onTest, onRefresh, onModelType }) {
  const [query, setQuery] = useState('')
  const menus = useAnchoredPicker('model-type')
  const models = connection.models
  const groups = useMemo(() => modelGroups(models, query), [models, query])
  const long = models.length >= SEARCH_FROM
  return (
    <section className="mdl-block" aria-label={`Models on ${connection.name}`}>
      <div className="mdl-side">
        <h4>{models.length === 1 ? '1 model' : `${models.length} models`}</h4>
        {onTest && !voiceOnly(connection) && <p className="mdl-quiet">A test sends the model one or two short messages.</p>}
      </div>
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
                {group.models.map((model) => (
                  <ModelRow
                    key={model.id}
                    model={model}
                    test={tests?.[model.id]}
                    pending={pending === `model:${model.id}`}
                    menus={menus}
                    onTest={group.id === 'chat' ? onTest : null}
                    onModelType={onModelType}
                  />
                ))}
              </ul>
            </div>
          ))}
        </div>
        {onRefresh && (
          <button type="button" className="mdl-text-button mdl-refresh" aria-disabled={refreshing || undefined} onClick={() => { if (!refreshing) onRefresh() }}>
            {refreshing ? 'Refreshing…' : 'Refresh list'}
          </button>
        )}
      </div>
    </section>
  )
}

function ModelRow({ model, test, pending, menus, onTest, onModelType }) {
  const id = model.id
  const name = prettyModelName(model.name || id)
  const maker = modelMaker(null, id, model.name)
  const type = model.type ?? 'chat'
  const busy = test?.state === 'waiting' || test?.state === 'running'
  // An earlier pass is worth showing too: it says which models are left to try.
  const result = test ?? (type === 'chat' && model.tested && model.tools !== false ? modelTestResult(null) : null)
  const note = test?.state === 'failed' && test.detail ? test.detail : modelFacts(model)
  return (
    <li>
      <span className="mdl-model-mark" aria-hidden="true">{maker && <ModelMark maker={maker} size={15} />}</span>
      <span className="mdl-model-name">
        <span>{name}</span>
        {note && <small>{note}</small>}
      </span>
      <span className="mdl-model-result" data-state={result?.state} role="status">
        {result && (
          <>
            {result.state === 'running' && <ArrowClockwise size={13} className="dv-spin" aria-hidden="true" />}
            {result.state === 'ok' && <Check size={13} weight="bold" aria-hidden="true" />}
            {result.state === 'failed' && <Warning size={13} weight="fill" aria-hidden="true" />}
            {result.text}
          </>
        )}
      </span>
      {onTest && (
        <button type="button" className="dv-act mdl-model-test" aria-label={`Test ${name}`} aria-disabled={busy || undefined} onClick={() => { if (!busy) onTest(id) }}>Test</button>
      )}
      {onModelType && (
        <button type="button" className="mdl-model-more" aria-label={`What ${name} is for`} title="What this model is for" aria-disabled={pending || undefined} {...menus.trigger(id)}>
          <DotsThree size={16} weight="bold" aria-hidden="true" />
        </button>
      )}
      {menus.isOpen(id) && (
        <PickerMenu
          label="Use this model for"
          hideSearch
          items={MODEL_TYPES}
          selectedId={type}
          onChoose={(next) => {
            menus.close()
            if (next !== type) onModelType(id, next)
          }}
          {...menus.menu}
        />
      )}
    </li>
  )
}
