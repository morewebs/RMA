// Everything about one bot that is not the conversation: what it does on its
// own, what it knows, what it may touch, where it works. One list, and each
// row opens in the same panel.

import { useEffect, useMemo, useRef, useState } from 'react'
import {
  ArrowCounterClockwise, Brain, CaretDown, CaretLeft, CaretRight, ClockCounterClockwise, Copy, Cpu, Eye, EyeSlash, FileText,
  Files, FolderSimple, Globe, PencilSimple, Play, Plugs, Repeat, ShieldCheck, Trash, X,
} from '@phosphor-icons/react'
import { BotAccess, BotConnection, BotConnections, connectionName } from './BotConnections.jsx'
import BotFace from './BotFace.jsx'
import { BotStatus, GroupFace } from './BotList.jsx'
import BotGuard from './BotGuard.jsx'
import BotLook from './BotLook.jsx'
import { BotMemory, BotMemoryHistory } from './BotMemory.jsx'
import BotServer from './BotServer.jsx'
import BotSchedule from './BotSchedule.jsx'
import PickerMenu from './PickerMenu.jsx'
import Toggle from './Toggle.jsx'
import { BotRunNotice, BotRunPickers, useBotRun } from './BotRun.jsx'
import { PanelPick, PanelRow } from './bot-panel-parts.jsx'
import { HarnessMark } from './brand-marks.jsx'
import { runTitle, runWord } from './bot-chats.js'
import { parseBotSchedule, summarizeBotSchedule } from './bot-schedule.js'
import {
  PERMISSION_MODES, aguiFrameworkLabel, connectorSpec, partitionBotThreads,
} from './bots.js'
import { fileChanges } from './changes.js'
import { errorCopy } from './error-copy.js'
import { harnessLabel } from './harness-names.js'
import { BOT_PERMISSIONS, rememberPermission } from './last-permission.js'
import { projectName } from './projects.js'
import { relativeTime } from './relative-time.js'
import { armRow, clearRow, rowIsArmed } from './row-confirm.js'
import './bot-panel.css'

const base = (path) => String(path ?? '').split(/[\\/]/).filter(Boolean).pop() ?? ''
const words = (count, one, many = `${one}s`) => `${count} ${count === 1 ? one : many}`
const when = (session) => relativeTime(session.last_prompt_at || session.updated_at || session.created_at)

/// A long text the bot reads, edited in place.
function Editor({ value, label, placeholder, onSave }) {
  const [draft, setDraft] = useState(value)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState(null)
  useEffect(() => setDraft(value), [value])
  const save = async () => {
    setBusy(true)
    setError(null)
    try {
      await onSave(draft)
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setBusy(false)
    }
  }
  const changed = draft !== value
  return (
    <div className="bp-editor">
      <textarea className="pv" value={draft} aria-label={label} placeholder={placeholder} onChange={(event) => setDraft(event.target.value)} />
      <div className="bp-editor-foot">
        {error && <span role="alert">{error}</span>}
        <button type="button" className="bt-btn bt-btn--sm" disabled={!changed || busy} onClick={() => setDraft(value)}>Cancel</button>
        <button type="button" className="bt-btn bt-btn--sm bt-btn--primary" disabled={!changed || busy} onClick={save}>{busy ? 'Saving…' : 'Save'}</button>
      </div>
    </div>
  )
}

function useRoutines(api, botId, open) {
  const [rows, setRows] = useState(null)
  const load = useMemo(() => async () => {
    if (!api?.ready || typeof api.call !== 'function') return setRows([])
    const answer = await api.call('GET', '/routines').catch(() => null)
    const all = Array.isArray(answer?.rows) ? answer.rows : Array.isArray(answer?.routines) ? answer.routines : []
    return setRows(all.filter((row) => row.bot_id === botId && (row.kind ?? 'routine') === 'routine'))
  }, [api, botId])
  useEffect(() => {
    if (open) void load()
  }, [open, load])
  return [rows ?? [], load]
}

function Routines({ bot, api, onSchedule, onToggleAutomation, onPromoteSuggestion, onDismissSuggestion, onConnect, onAutomations, onOpenChat }) {
  const { config } = bot
  const [routines, reload] = useRoutines(api, config.id, true)
  const [busy, setBusy] = useState(null)
  const [error, setError] = useState(null)
  const automations = bot.automations ?? []
  const suggestions = bot.suggestions ?? []
  const { active } = partitionBotThreads(bot.threads)
  const act = async (id, action) => {
    setBusy(id)
    setError(null)
    try {
      const answer = await api.call('POST', `/routines/${encodeURIComponent(id)}/${action}`)
      if (answer?.error) throw new Error(answer.error)
      if (action === 'run' && answer?.session_id) return onOpenChat(answer.session_id)
      await reload()
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setBusy(null)
    }
    return undefined
  }
  return (
    <div className="bp-section">
      <p className="bp-hint">What {config.name} does without being asked. Results never replace your conversation.</p>
      {error && <p className="bp-error" role="alert">{error}</p>}
      {active.length > 0 && <>
        <h4>Open work</h4>
        <ul className="bp-items">
          {active.map((thread) => (
            <li key={thread.id}><span><b className="pv">{thread.title}</b><small>{thread.status === 'in_progress' ? 'In progress' : 'Waiting'}</small></span></li>
          ))}
        </ul>
      </>}
      {(routines.length > 0 || automations.length > 0) && (
        <ul className="bp-items">
          {routines.map((routine) => (
            <li key={routine.id}>
              <span>
                <b className="pv">{routine.name}</b>
                <small className="pv">{routine.starts ?? routine.cron_5}{routine.last_error ? ` · ${routine.last_error}` : ''}</small>
              </span>
              <button type="button" className="bp-icon" disabled={busy === routine.id} aria-label={`Run ${routine.name} now`} title="Run now"
                onClick={() => act(routine.id, 'run')}><Play size={14} aria-hidden="true" /></button>
              <Toggle checked={routine.enabled !== false} label={`${routine.enabled === false ? 'Resume' : 'Pause'} ${routine.name}`}
                onChange={() => act(routine.id, routine.enabled === false ? 'resume' : 'pause')} />
            </li>
          ))}
          {automations.map((auto) => (
            <li key={auto.id}>
              <span><b className="pv">{auto.name}</b><small>{auto.schedule_or_event || auto.trigger_type}</small></span>
              <Toggle checked={!auto.paused} onChange={() => onToggleAutomation(config.id, auto.id)} label={`${auto.paused ? 'Resume' : 'Pause'} ${auto.name}`} />
            </li>
          ))}
        </ul>
      )}
      <BotSchedule label="Look around" value={config.look_around_cron} onChange={(value) => onSchedule('look_around_cron', value)} />
      <BotSchedule label="Tidy memory" value={config.memory_upkeep_cron} onChange={(value) => onSchedule('memory_upkeep_cron', value)} />
      {suggestions.length > 0 && <>
        <h4>Automations and suggestions</h4>
        <ul className="bp-items">
          {suggestions.map((item) => (
            <li key={item.id}>
              <span><b>{item.title}</b>{item.detail && <small>{item.detail}</small>}</span>
              {item.action_kind === 'connectors'
                ? <button type="button" className="bt-btn bt-btn--sm" onClick={onConnect}>Connect</button>
                : <button type="button" className="bt-btn bt-btn--sm" onClick={() => onPromoteSuggestion(config.id, item.id)}>Add paused</button>}
              <button type="button" className="bp-icon" aria-label={`Dismiss ${item.title}`} title="Dismiss" onClick={() => onDismissSuggestion(config.id, item.id)}>
                <X size={12} aria-hidden="true" />
              </button>
            </li>
          ))}
        </ul>
      </>}
      {onAutomations && <button type="button" className="bp-link" onClick={onAutomations}>Set up a routine in Automations</button>}
    </div>
  )
}

function FilesSection({ chat, onChanges, onCanvas }) {
  const { files = [] } = useMemo(() => fileChanges(chat?.timeline ?? []), [chat?.timeline])
  return (
    <div className="bp-section">
      {files.length > 0 ? (
        <ul className="bp-items">
          {files.map((file) => (
            <li key={file.key}>
              <button type="button" onClick={onChanges} title={file.path}>
                <FileText size={15} aria-hidden="true" />
                <span><b className="pv">{base(file.path)}</b><small className="pv">{file.op === 'added' ? 'New' : file.op === 'deleted' ? 'Deleted' : 'Edited'}{' · '}{file.path}</small></span>
              </button>
            </li>
          ))}
        </ul>
      ) : <p className="bp-hint">Files this conversation creates or changes show here.</p>}
      {chat && onCanvas && <button type="button" className="bt-btn bt-btn--sm" onClick={onCanvas}>Open the canvas</button>}
    </div>
  )
}

function Runs({ label, sessions, activeId, onOpen, isRun = false }) {
  if (!sessions.length) return null
  return <>
    <h4>{label}</h4>
    <ul className="bp-items">
      {sessions.map((session) => (
        <li key={session.id}>
          <button type="button" aria-current={session.id === activeId ? 'true' : undefined} onClick={() => onOpen(session.id)}>
            <span>
              <b className="pv">{(isRun ? runTitle(session) : session.title?.trim()) || 'Conversation'}</b>
              <small>{isRun ? `${runWord(session)} · ` : ''}{when(session)}</small>
            </span>
            <CaretRight size={12} aria-hidden="true" />
          </button>
        </li>
      ))}
    </ul>
  </>
}

function Earlier({ earlier, runs, activeId, onOpenChat }) {
  if (!earlier.length && !runs.length) return <div className="bp-section"><p className="bp-hint">Conversations you leave with Start fresh stay here.</p></div>
  return (
    <div className="bp-section">
      <Runs label="Conversations" sessions={earlier} activeId={activeId} onOpen={onOpenChat} />
      <Runs label="On its own" sessions={runs} activeId={activeId} onOpen={onOpenChat} isRun />
    </div>
  )
}

/// One press arms it, the next one does it; looking away disarms it.
function Armed({ id, armed, setArmed, icon, label, confirm, onConfirm }) {
  const on = rowIsArmed(armed, id)
  return (
    <button type="button" className={`bp-action is-danger${on ? ' is-armed' : ''}`} onBlur={() => on && setArmed(clearRow())}
      onKeyDown={(event) => {
        if (event.key !== 'Escape' || !on) return
        event.preventDefault()
        event.stopPropagation()
        setArmed(clearRow())
      }}
      onClick={() => {
        if (!on) return setArmed(armRow(armed, id))
        setArmed(clearRow())
        return onConfirm()
      }}>
      {icon}{on ? confirm : label}
    </button>
  )
}

function connectionTitle(bot, inner) {
  if (inner.startsWith('add-')) return connectorSpec(inner.slice(4))?.label ?? 'New connection'
  const entry = bot.connectors?.connectors?.[Number(inner)]
  return entry ? connectionName(entry) : 'Connection'
}

export default function BotDetails({
  bot, status, chat = null, earlier = [], runs = [], activeId = null, allBots = [], harnesses = [], projects = [], api = null, machine = null,
  section, onSection, onClose, onSave, vault, onTestServer, onOpenChat, onChanges, onCanvas = null, onAutomations = null,
  onDuplicate, onToggleHide, onResetMemory, onDelete, onUndoMemory,
  onToggleAutomation, onPromoteSuggestion, onDismissSuggestion, ...guard
}) {
  const [armed, setArmed] = useState(null)
  const [picker, setPicker] = useState(null)
  const [error, setError] = useState(null)
  const { config } = bot
  const [routines] = useRoutines(api, config.id, section == null)
  useEffect(() => { setArmed(null); setError(null) }, [config.id])
  const hidden = Boolean(bot.preferences?.hidden)
  const appName = harnessLabel(config.harness_id, harnesses) || config.harness_id
  const server = config.backend && config.backend.kind !== 'local_app'
  const run = useBotRun(config, machine)
  const connected = (bot.connectors?.connectors ?? []).filter((entry) => entry.enabled)
  const working = routines.filter((row) => row.enabled !== false).length + (bot.automations ?? []).filter((auto) => !auto.paused).length
  const rules = (bot.guard_rules ?? []).length
  const project = projects.find((each) => each.folders?.includes(config.works_in))

  const save = async (patch) => {
    setError(null)
    try {
      await onSave(patch)
    } catch (err) {
      setError(errorCopy(err))
    }
  }
  const schedule = (key, value) => {
    // A half-typed expression is kept in the field, not sent.
    if (value != null && value !== '@auto' && value.trim().split(/\s+/).length !== 5) return
    void save({ config: { [key]: value } })
  }

  const rows = [
    { id: 'app', icon: Cpu, label: 'App and model', value: server ? 'On a server' : run.modelName, app: server ? null : config.harness_id },
    { id: 'routines', icon: Repeat, label: 'Routines', value: working ? `${working} on` : summarizeBotSchedule(parseBotSchedule(config.look_around_cron)) },
    { id: 'files', icon: Files, label: 'Files', value: '' },
    { id: 'instructions', icon: FileText, label: 'Instructions', value: bot.soul_md.trim() ? '' : 'None yet' },
    { id: 'memory', icon: Brain, label: 'Memory', value: config.memory_mode === 'harness_native' ? 'Kept by the App' : '' },
    { id: 'connections', icon: Plugs, label: 'Connections', value: connected.map(connectionName).join(', ') || 'None' },
    { id: 'guard', icon: ShieldCheck, label: 'Safety Guard', value: rules ? words(rules, 'rule') : 'Standard' },
    { id: 'works-in', icon: FolderSimple, label: 'Works in', value: (project ? projectName(project) : null) ?? (config.works_in ? base(config.works_in) : 'Its own folder') },
    { id: 'earlier', icon: ClockCounterClockwise, label: 'Earlier conversations', value: earlier.length + runs.length || '' },
  ]
  // A step further in is named after where it starts: `connections/who`.
  const [top, inner = null] = section?.split('/') ?? []
  const parent = inner ? top : null
  const title = {
    look: 'Name and face', 'app/server': 'An agent on a server', 'memory/history': 'Memory history', 'connections/who': 'Who may use it',
    'guard/words': 'Rules in your own words', 'guard/try': 'Try an action',
  }[section] ?? (top === 'connections' && inner ? connectionTitle(bot, inner) : rows.find((row) => row.id === top)?.label)
  const back = () => onSection(parent)

  // Going in or out leaves the keyboard on something: the way back, or the row
  // that was opened.
  const root = useRef(null)
  const backButton = useRef(null)
  const from = useRef(section)
  useEffect(() => {
    const left = from.current
    from.current = section
    const panel = root.current
    if (left === section || (document.activeElement !== document.body && !panel.contains(document.activeElement))) return
    const row = left?.startsWith(section ? `${section}/` : '') ? panel.querySelector(`[data-step="${CSS.escape(left)}"]`) : null
    ;(row ?? backButton.current)?.focus({ preventScroll: true })
  }, [section])

  // One step back at a time; the first screen closes the panel.
  const stepBack = (event) => {
    if (event.key !== 'Escape' || !section || event.defaultPrevented) return
    event.preventDefault()
    event.stopPropagation()
    back()
  }

  return (
    <div ref={root} className="bp-steps" onKeyDown={stepBack}>
      <header className="bp-panel-head">
        {section
          ? <button ref={backButton} type="button" className="bp-icon" aria-label={parent ? 'Back' : 'Back to the bot'} title="Back" onClick={back}><CaretLeft size={16} aria-hidden="true" /></button>
          : <span className="bp-icon" aria-hidden="true" />}
        <h2>{title ?? ''}</h2>
        <button type="button" className="bp-icon" aria-label="Close" title="Close" onClick={onClose}><X size={16} aria-hidden="true" /></button>
      </header>
      <div className={`bp-panel-body${section ? ' is-section' : ''}`} key={section ?? 'all'} tabIndex={-1}>
        {error && <p className="bp-error" role="alert">{error}</p>}
        {!section && <>
          <div className="bp-ident">
            <button type="button" className="bp-ident-face" aria-label={`Edit ${config.name}: name and face`} title="Edit name and face" data-step="look" onClick={() => onSection('look')}>
              <BotFace botId={config.id} avatar={config.avatar} dim={config.paused} />
              <span className="bp-ident-edit" aria-hidden="true"><PencilSimple size={12} /></span>
            </button>
            <strong className="pv">{config.name}</strong>
            <span className="bp-ident-sub pv">{config.title || `@${config.handle}`}</span>
            <BotStatus status={status} />
          </div>
          <nav className="bp-nav" aria-label={`About ${config.name}`}>
            {rows.map(({ id, icon: Icon, label, value, app }) => (
              <button key={id} type="button" data-step={id} onClick={() => onSection(id)}>
                <Icon size={16} aria-hidden="true" /><span>{label}</span><small className="pv">{app && <><HarnessMark harness={app} size={14} /><span className="bp-sr">{appName}, </span></>}{value}</small><CaretRight size={12} aria-hidden="true" />
              </button>
            ))}
          </nav>
          <div className="bp-nav bp-nav--end">
            <button type="button" className="bp-action" onClick={() => onDuplicate(config.id)}><Copy size={16} aria-hidden="true" />Duplicate</button>
            <button type="button" className="bp-action" onClick={() => onToggleHide(config.id)}>
              {hidden ? <Eye size={16} aria-hidden="true" /> : <EyeSlash size={16} aria-hidden="true" />}{hidden ? 'Unhide' : 'Hide'}
            </button>
            <Armed id="reset" armed={armed} setArmed={setArmed} icon={<ArrowCounterClockwise size={16} aria-hidden="true" />}
              label="Reset memory" confirm="Confirm reset memory" onConfirm={() => onResetMemory(config.id)} />
            <Armed id="delete" armed={armed} setArmed={setArmed} icon={<Trash size={16} aria-hidden="true" />}
              label="Delete" confirm={`Delete ${config.name}? Press again`} onConfirm={() => onDelete(config.id)} />
          </div>
        </>}
        {section === 'routines' && <Routines bot={bot} api={api} onSchedule={schedule} onToggleAutomation={onToggleAutomation}
          onPromoteSuggestion={onPromoteSuggestion} onDismissSuggestion={onDismissSuggestion} onConnect={() => onSection('connections')} onAutomations={onAutomations} onOpenChat={onOpenChat} />}
        {section === 'files' && <FilesSection chat={chat} onChanges={onChanges} onCanvas={onCanvas} />}
        {section === 'instructions' && <div className="bp-section is-tall">
          <p className="bp-hint">Who it is and how it should work. It reads this at the start of every conversation.</p>
          <Editor value={bot.soul_md} label="Instructions" placeholder="For example: You look after my release notes. Keep them short, and ask before you publish."
            onSave={(text) => onSave({ soul_md: text })} />
        </div>}
        {section === 'look' && <BotLook bot={bot} onSave={onSave} onDone={back} />}
        {section === 'memory' && <BotMemory bot={bot} onSave={onSave} onUndo={onUndoMemory} onHistory={() => onSection('memory/history')}
          editor={<Editor value={bot.memory_md} label="Memory" placeholder="Nothing remembered yet" onSave={(text) => onSave({ memory_md: text })} />} />}
        {section === 'memory/history' && <BotMemoryHistory bot={bot} onRestore={onUndoMemory} onDone={back} />}
        {section === 'connections' && <BotConnections bot={bot} allBots={allBots} onSave={onSave} onSection={onSection} />}
        {section === 'connections/who' && <BotAccess bot={bot} onSave={onSave} onDone={back} />}
        {top === 'connections' && inner && inner !== 'who' && <BotConnection bot={bot} at={inner} vault={vault} onSave={onSave} onDone={back} />}
        {section === 'app/server' && <BotServer bot={bot} vault={vault} onTest={onTestServer} onSave={onSave} onDone={back} />}
        {top === 'guard' && <BotGuard bot={bot} view={inner} onSection={onSection} {...guard} />}
        {section === 'works-in' && <div className="bp-section">
          <p className="bp-hint">New conversations start in this folder. Conversations you already have keep theirs.</p>
          <button type="button" className="bp-field" data-picker="bot-works-in" aria-haspopup="listbox" aria-expanded={Boolean(picker)}
            onClick={(event) => setPicker(picker ? null : event.currentTarget)}>
            <FolderSimple size={16} aria-hidden="true" />
            <span className="pv">{(project ? projectName(project) : null) ?? (config.works_in ? base(config.works_in) : 'Its own folder')}</span>
            <CaretDown size={12} aria-hidden="true" />
          </button>
          {config.works_in && <small className="bp-path pv">{config.works_in}</small>}
          {picker && (
            <PickerMenu label="Works in" portal opener={picker} hideSearch={projects.length < 8} selectedId={config.works_in ?? ''}
              items={[{ id: '', name: 'Its own folder' }, ...projects.filter((each) => each.folders?.[0]).map((each) => ({ id: each.folders[0], name: projectName(each) }))]}
              onChoose={(id) => { setPicker(null); void save({ config: { works_in: id || null } }) }} onClose={() => setPicker(null)} />
          )}
          <div className="bp-switch">
            <span>Run commands only in its own folder<small>RMA remembers this, but does not hold the bot to it yet.</small></span>
            <Toggle checked={Boolean(config.isolated_computer)} label="Run commands only in its own folder" onChange={() => save({ config: { isolated_computer: !config.isolated_computer } })} />
          </div>
        </div>}
        {section === 'app' && <div className="bp-section">
          {server ? <>
            <p className="bp-hint">Its agent runs on a server, which chooses its own model.</p>
            <PanelRow icon={Globe} step="app/server" label={aguiFrameworkLabel(config.backend.kind === 'remote_mastra' ? 'mastra' : config.backend.framework)}
              detail={config.backend.endpoint || config.backend.base_url} onClick={() => onSection('app/server')} />
            <PanelPick label="Permission" value={config.permission_mode} picker="bot-permission"
              items={PERMISSION_MODES.map((mode) => ({ id: mode.id, name: mode.label, detail: mode.note }))}
              onChange={(id) => { rememberPermission(BOT_PERMISSIONS.id, id, BOT_PERMISSIONS.permission_modes); void save({ config: { permission_mode: id } }) }} />
            <div className="bp-nav"><Armed id="local" armed={armed} setArmed={setArmed} icon={<HarnessMark harness={config.harness_id} size={16} />}
              label={`Run it in ${appName} instead`} confirm="Forget this server? Press again" onConfirm={() => save({ config: { backend: null } })} /></div>
          </> : <>
            <BotRunPickers run={run} value={config} onChange={(patch) => save({ config: patch })} />
            <BotRunNotice run={run} />
            <p className="bp-hint">New conversations and routines use this. An open conversation keeps its own until you change it there.</p>
            <button type="button" className="bp-link" data-step="app/server" onClick={() => onSection('app/server')}>Use an agent on a server instead</button>
          </>}
        </div>}
        {section === 'earlier' && <Earlier earlier={earlier} runs={runs} activeId={activeId} onOpenChat={onOpenChat} />}
      </div>
    </div>
  )
}

/// The same panel for a group: who is in it, and what was said before.
export function GroupDetails({ group, members, earlier = [], runs = [], activeId = null, onClose, onOpenBot, onOpenChat, onDeleteGroup }) {
  const [armed, setArmed] = useState(null)
  return (
    <>
      <header className="bp-panel-head">
        <span className="bp-icon" aria-hidden="true" /><h2 />
        <button type="button" className="bp-icon" aria-label="Close" title="Close" onClick={onClose}><X size={16} aria-hidden="true" /></button>
      </header>
      <div className="bp-panel-body">
        <div className="bp-ident"><GroupFace bots={members} /><strong className="pv">{group.name}</strong><span className="bp-ident-sub">{words(members.length, 'bot')}</span></div>
        <nav className="bp-nav" aria-label="Bots in this group">
          {members.map(({ config }) => (
            <button key={config.id} type="button" onClick={() => onOpenBot(config.id)}>
              <BotFace botId={config.id} avatar={config.avatar} /><span className="pv">{config.name}</span><small>@{config.handle}</small><CaretRight size={12} aria-hidden="true" />
            </button>
          ))}
        </nav>
        {(earlier.length > 0 || runs.length > 0) && <Earlier earlier={earlier} runs={runs} activeId={activeId} onOpenChat={onOpenChat} />}
        <div className="bp-nav bp-nav--end">
          <Armed id="group" armed={armed} setArmed={setArmed} icon={<Trash size={16} aria-hidden="true" />}
            label="Remove group" confirm="Remove group? Press again" onConfirm={() => onDeleteGroup(group.id)} />
        </div>
      </div>
    </>
  )
}
