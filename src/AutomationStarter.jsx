import { useMemo, useRef, useState } from 'react'
import { ArrowRight, CaretDown, ChatCircle, FileText, HourglassMedium, Plus, TextAa, X } from '@phosphor-icons/react'
import { automationPresets, presetDraft, suggestPresets } from './automation-presets.js'
import { newChatStart, startRule } from './defaults.js'
import { useDialog } from './dialog-focus.js'
import { pickable } from './harness-manager.js'
import { projectName } from './projects.js'
import { readRule } from './rule-sentence.js'
import { messageBound } from './send-bound.js'
import { useConsole } from './state/console.jsx'
import { useHereWords } from './here-words.js'
import { useBack } from './use-back.js'

const PRESETS = automationPresets()

export default function AutomationStarter({ onClose, onDraft, limits = false }) {
  const { automations, capabilities, machines, projects, sessions } = useConsole()
  const here = useHereWords()
  const panelRef = useRef(null)
  const [description, setDescription] = useState('')
  const [scan, setScan] = useState(false)
  useBack(true, onClose)
  useDialog(panelRef, onClose)

  const suggestions = useMemo(() => scan ? suggestPresets({ sessions, projects, rules: automations }) : [],
    [scan, sessions, projects, automations])
  const bound = messageBound(description)

  const makeDraft = (event) => {
    event.preventDefault()
    if (!description.trim() || bound) return
    const projectRows = (projects ?? []).filter((project) => project.folders?.[0])
    const list = (machines ?? []).map((row) => row.machine).filter(Boolean)
    const rows = capabilities?.harnesses?.filter(pickable) ?? null
    const apps = rows?.map(({ id }) => id) ?? null
    const draft = readRule(description, {
      machines: list,
      projects: projectRows.map(projectName),
      apps,
      defaults: { harness: rows ? startRule(null, newChatStart(), rows).harness : undefined, machineId: list.find((machine) => machine.this_machine)?.id },
    })
    const project = projectRows.find((item) => projectName(item) === draft.project) ?? projectRows[0]
    onDraft({
      name: draft.name,
      trigger: { kind: draft.kind },
      schedule: draft.schedule,
      notes: draft.notes,
      harness: draft.harness,
      machine: draft.machineId,
      workspace: project?.folders[0] ?? '',
      task: draft.task,
    })
  }

  return (
    <div className="dv-modal-backdrop" onMouseDown={(event) => { if (event.target === event.currentTarget) onClose() }}>
      <div className="dv-modal am-starter-modal" ref={panelRef} tabIndex={-1} role="dialog" aria-modal="true" aria-label="New rule">
        <header className="am-modal-head">
          <div><h2>New rule</h2><p>Choose how to start. You’ll review the rule before saving.</p></div>
          <button type="button" className="dv-modal-close" aria-label="Close new rule" onClick={onClose}><X size={16} /></button>
        </header>

        <div className="am-modal-body">
          <button type="button" className="am-starter-row am-starter-blank" onClick={() => onDraft({})} autoFocus>
            <Plus size={19} aria-hidden="true" />
            <span><strong>Start from scratch</strong><small>Set the trigger, project, and task yourself.</small></span>
            <ArrowRight size={16} aria-hidden="true" />
          </button>

          {limits && (
            <button type="button" className="am-starter-row am-starter-marked" onClick={() => onDraft({ trigger: { kind: 'limit' } })}>
              <HourglassMedium size={19} aria-hidden="true" />
              <span><strong>When an App hits a limit</strong><small>Send a request, wait, and let the chat go on.</small></span>
              <ArrowRight size={16} aria-hidden="true" />
            </button>
          )}

          <section className="am-starter-section">
            <h3><TextAa size={17} aria-hidden="true" /> Describe a rule</h3>
            <form onSubmit={makeDraft}>
              <textarea rows={2} aria-label="Describe when the rule runs and what it does" value={description}
                onChange={(event) => setDescription(event.target.value)} spellCheck={false}
                placeholder="Every weekday at 18:00, check the failing tests." />
              {bound && <p className="am-starter-notice" role="status">{bound}</p>}
              <button type="submit" className="am-button" disabled={!description.trim() || Boolean(bound)}>
                Review draft <ArrowRight size={14} aria-hidden="true" />
              </button>
            </form>
          </section>

          <section className="am-starter-section">
            <h3><FileText size={17} aria-hidden="true" /> Templates</h3>
            <div className="am-template-list">
              {PRESETS.map((preset) => (
                <button key={preset.id} type="button" className="am-starter-row" onClick={() => onDraft(presetDraft(preset))}>
                  <span><strong>{preset.name}</strong><small>{preset.description}</small></span>
                  <ArrowRight size={15} aria-hidden="true" />
                </button>
              ))}
            </div>
          </section>

          <details className="am-suggestions" onToggle={(event) => setScan(event.currentTarget.open)}>
            <summary tabIndex={0}>
              <ChatCircle size={17} aria-hidden="true" /> Suggestions from local chats <CaretDown size={12} aria-hidden="true" />
            </summary>
            <p>{here('Checks recent chat titles on this computer.')} Nothing is sent or started.</p>
            {scan && (suggestions.length ? (
              <div className="am-template-list">
                {suggestions.map(({ key, workspace, preset, count }) => (
                  <button key={key} type="button" className="am-starter-row" onClick={() => onDraft({ ...presetDraft(preset), workspace })}>
                    <span><strong>{preset.name}</strong><small className="pv">{workspace} · {count} matching chat titles</small></span>
                    <ArrowRight size={15} aria-hidden="true" />
                  </button>
                ))}
              </div>
            ) : <p>No repeated tasks found in registered projects.</p>)}
          </details>
        </div>
      </div>
    </div>
  )
}
