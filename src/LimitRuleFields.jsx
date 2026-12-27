import { useState } from 'react'
import { ArrowBendDownRight, CaretDown, PaperPlaneTilt, Plus, X } from '@phosphor-icons/react'
import PickerMenu from './PickerMenu.jsx'
import { HarnessMark } from './brand-marks.jsx'
import { appTag, harnessLabel } from './harness-names.js'
import { errorCopy } from './error-copy.js'
import { projectName } from './projects.js'
import { LIMIT_METHODS, limitRuleBody, requestProblem, testLine } from './limit-rule.js'
import './limit-rules.css'

/// The App and the chats, in the Trigger section of the form.
export function LimitTrigger({ draft, onChange, apps, projects, picker, openPicker, closePicker }) {
  const appName = draft.harness ? harnessLabel(apps.find((app) => app.id === draft.harness) ?? draft.harness) : null
  const project = projects.find((p) => p.folders.includes(draft.workspace))
  const chats = !draft.workspace ? 'All chats' : project ? projectName(project) : draft.workspace
  const at = picker && { left: picker.x, top: picker.y }
  return (
    <div className="lr-fields">
      <div className="af-then">
        <div className="af-then-cell">
          <span className="af-label">App</span>
          <button type="button" className="af-pick" aria-label={appName ? `App: ${appName}` : 'Choose App'}
            aria-haspopup="listbox" aria-expanded={picker?.kind === 'limit-app'} onClick={openPicker('limit-app')}>
            {appName && <HarnessMark harness={draft.harness} size={14} />}
            <span>{appName ?? 'Choose App'}</span>
            <CaretDown size={12} aria-hidden="true" />
          </button>
          {picker?.kind === 'limit-app' && (
            <PickerMenu label="App" searchPlaceholder="Search apps" groups={null} selectedId={draft.harness ?? ''}
              items={apps.map((app) => ({ id: app.id, name: harnessLabel(app), tag: appTag(app.id) }))}
              renderIcon={(app) => <HarnessMark harness={app.id} size={16} />}
              onChoose={(harness) => { onChange({ harness }); closePicker() }} onClose={closePicker} anchor={at} />
          )}
        </div>
        <div className="af-then-cell">
          <span className="af-label">Chats</span>
          <button type="button" className="af-pick" aria-label={`Chats: ${chats}`}
            aria-haspopup="listbox" aria-expanded={picker?.kind === 'limit-chats'} onClick={openPicker('limit-chats')}>
            <span className={draft.workspace ? 'pv' : undefined}>{chats}</span>
            <CaretDown size={12} aria-hidden="true" />
          </button>
          {picker?.kind === 'limit-chats' && (
            <PickerMenu label="Chats" searchPlaceholder="Search projects" groups={null} selectedId={draft.workspace}
              items={[{ id: '', name: 'All chats' }, ...projects.map((p) => ({ id: p.folders[0], name: projectName(p), veiled: true }))]}
              onChoose={(workspace) => { onChange({ workspace }); closePicker() }} onClose={closePicker} anchor={at} />
          )}
        </div>
      </div>
      <p className="af-when-note">Your bots’ chats are left out.</p>
    </div>
  )
}

/// The request, and what happens after it.
export function LimitSteps({ draft, onChange, ruleId, onTest, picker, openPicker, closePicker }) {
  const [testing, setTesting] = useState(false)
  const [tested, setTested] = useState(null)
  const change = (part) => {
    setTested(null)
    onChange(part)
  }
  const setHeader = (at, part) => change({ headers: draft.headers.map((header, i) => (i === at ? { ...header, ...part } : header)) })
  const problem = requestProblem(draft)
  const test = async () => {
    setTesting(true)
    setTested(null)
    try {
      setTested(await onTest(limitRuleBody(draft, { id: ruleId })))
    } catch (err) {
      setTested({ ok: false, error: errorCopy(err) })
    } finally {
      setTesting(false)
    }
  }
  return (
    <>
      <section className="af-section" aria-labelledby="af-request-title">
        <h3 id="af-request-title"><PaperPlaneTilt size={17} aria-hidden="true" /> Send a request</h3>
        <div className="lr-fields">
        <div className="lr-address">
          <button type="button" className="af-pick" aria-label={`Method: ${draft.method}`}
            aria-haspopup="listbox" aria-expanded={picker?.kind === 'limit-method'} onClick={openPicker('limit-method')}>
            <span>{draft.method}</span>
            <CaretDown size={12} aria-hidden="true" />
          </button>
          {picker?.kind === 'limit-method' && (
            <PickerMenu label="Method" hideSearch compact groups={null} selectedId={draft.method}
              items={LIMIT_METHODS.map((id) => ({ id, name: id }))}
              onChoose={(method) => { change({ method }); closePicker() }} onClose={closePicker}
              anchor={{ left: picker.x, top: picker.y }} />
          )}
          <input className="lr-field pv" type="url" inputMode="url" aria-label="Address" placeholder="http://localhost:3000/limit"
            value={draft.url} spellCheck={false} autoComplete="off" onChange={(e) => change({ url: e.target.value })} />
        </div>
        {draft.headers.map((header, i) => (
          <div className="lr-header" key={i}>
            <input className="lr-field" aria-label="Header name" placeholder="Header" value={header.name} spellCheck={false} autoComplete="off"
              onChange={(e) => setHeader(i, { name: e.target.value, saved: false })} />
            <input className="lr-field pv" aria-label={`Value of ${header.name || 'the header'}`} placeholder={header.saved ? 'Saved on this computer' : 'Value'}
              value={header.value} spellCheck={false} autoComplete="off" onChange={(e) => setHeader(i, { value: e.target.value })} />
            <button type="button" className="am-icon" aria-label="Remove this header" title="Remove"
              onClick={() => change({ headers: draft.headers.filter((_, at) => at !== i) })}>
              <X size={14} aria-hidden="true" />
            </button>
          </div>
        ))}
        {draft.method !== 'GET' && (
          <textarea className="af-task lr-body" aria-label="Body" placeholder="Body, if the address needs one" spellCheck={false}
            value={draft.body} onChange={(e) => change({ body: e.target.value })} />
        )}
        <div className="lr-actions">
          <button type="button" className="am-button" onClick={() => change({ headers: [...draft.headers, { name: '', value: '', saved: false }] })}>
            <Plus size={14} aria-hidden="true" /> Header
          </button>
          <button type="button" className="am-button" disabled={testing || Boolean(problem) || !draft.harness} onClick={test}>
            {testing ? 'Sending…' : 'Test request'}
          </button>
          <p className="lr-tested" role="status" data-ok={tested ? Boolean(tested.ok) : undefined}>{tested && testLine(tested)}</p>
        </div>
        </div>
      </section>
      <section className="af-section" aria-labelledby="af-goon-title">
        <h3 id="af-goon-title"><ArrowBendDownRight size={17} aria-hidden="true" /> Then go on</h3>
        <div className="lr-then">
          <label className="lr-wait">
            <span className="af-label">Wait (seconds)</span>
            <input className="lr-field" type="number" inputMode="numeric" min="0" max="3600" step="1" value={draft.wait}
              onChange={(e) => change({ wait: e.target.value })} />
          </label>
          <label className="lr-say">
            <span className="af-label">Send to the chat</span>
            <input className="lr-field" value={draft.text} placeholder="continue" spellCheck={false} dir="auto"
              onChange={(e) => change({ text: e.target.value })} />
          </label>
        </div>
        <p className="af-when-note">
          The chat goes on only when the address answers with success. After three tries in a row without a finished reply, RMA stops trying. If you write in the chat first, nothing is sent.
        </p>
      </section>
    </>
  )
}
