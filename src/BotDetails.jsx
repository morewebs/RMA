// Everything about one bot that is not the conversation: what it does on its
// own, what it knows, what it may touch, where it works. One list, and each
// row opens in the same panel.

import { useEffect, useMemo, useState } from 'react'
import {
  ArrowCounterClockwise, Brain, CaretDown, CaretLeft, CaretRight, ClockCounterClockwise, Copy, Cpu, Eye, EyeSlash, FileText,
  Files, FolderSimple, PencilSimple, Play, Plugs, Repeat, ShieldCheck, Trash, X,
} from '@phosphor-icons/react'
import BotFace from './BotFace.jsx'
import { BotStatus, GroupFace } from './BotList.jsx'
import BotGuard from './BotGuard.jsx'
import BotSchedule from './BotSchedule.jsx'
import PickerMenu from './PickerMenu.jsx'
import Toggle from './Toggle.jsx'
import { BotRunNotice, BotRunPickers, useBotRun } from './BotRun.jsx'
import { runTitle, runWord } from './bot-chats.js'
import { parseBotSchedule, summarizeBotSchedule } from './bot-schedule.js'
import {
  backendDisplayLabel, connectorLabel, listMemorySnapshots, memoryModeLabel, partitionBotThreads, permissionModeLabel,
} from './bots.js'
import { fileChanges } from './changes.js'
import { errorCopy } from './error-copy.js'
import { harnessLabel } from './harness-names.js'
import { projectName } from './projects.js'
import { relativeTime } from './relative-time.js'
import { armRow, clearRow, rowIsArmed } from './row-confirm.js'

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

function Routines({ bot, api, onSchedule, onToggleAutomation, onPromoteSuggestion, onDismissSuggestion, onEdit, onAutomations, onOpenChat }) {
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
                ? <button type="button" className="bt-btn bt-btn--sm" onClick={() => onEdit('connectors')}>Connect</button>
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

function Memory({ bot, onSave, onUndoMemory, onEdit }) {
  const snapshots = listMemorySnapshots(bot.memory_history)
  const own = bot.config.memory_mode === 'harness_native'
  return (
    <div className="bp-section is-tall">
      <p className="bp-hint">
        {own ? 'The App keeps its own memory for this bot, so these notes are not used.' : 'What it carries from one conversation to the next.'}
      </p>
      <Editor value={bot.memory_md} label="Memory" placeholder="Nothing remembered yet" onSave={(text) => onSave({ memory_md: text })} />
      <div className="bp-actions">
        {snapshots.length > 0 && (
          <button type="button" className="bt-btn bt-btn--sm" title={`Restore ${snapshots[0].id}`} onClick={() => onUndoMemory(bot.config.id)}>
            <ArrowCounterClockwise size={12} aria-hidden="true" />Undo last change
          </button>
        )}
        <button type="button" className="bt-btn bt-btn--sm" onClick={() => onEdit('memory')}>
          {snapshots.length > 0 ? `History (${snapshots.length})` : 'Memory settings'}
        </button>
      </div>
    </div>
  )
}

function Connections({ bot, handles, onEdit }) {
  const entries = bot.connectors?.connectors ?? []
  return (
    <div className="bp-section">
      {entries.length > 0 ? (
        <ul className="bp-items">
          {entries.map((entry) => (
            <li key={entry.kind}><span><b>{connectorLabel(entry.kind)}</b><small>{entry.enabled ? 'On' : 'Off'}</small></span></li>
          ))}
        </ul>
      ) : <p className="bp-hint">Reach this bot from Slack, GitHub and other places, or let it act there.</p>}
      <div className="bp-actions">
        <button type="button" className="bt-btn bt-btn--sm" onClick={() => onEdit('connectors')}>{entries.length ? 'Manage' : 'Connect'}</button>
        <button type="button" className="bt-btn bt-btn--sm" onClick={() => onEdit('acl')}>Who may use it</button>
      </div>
      <h4>Other bots</h4>
      <p className="bp-hint">{handles.length ? `Can ask: ${handles.join(', ')}` : 'It cannot ask any other bot for help yet.'}</p>
      <button type="button" className="bt-btn bt-btn--sm" onClick={() => onEdit('soul')}>Change</button>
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

export default function BotDetails({
  bot, status, chat = null, earlier = [], runs = [], activeId = null, allBots = [], harnesses = [], projects = [], api = null, machine = null,
  section, onSection, onClose, onSave, onEdit, onOpenChat, onChanges, onCanvas = null, onAutomations = null,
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
  const runtime = backendDisplayLabel(config, appName)
  const run = useBotRun(config, machine)
  const byId = new Map(allBots.map((each) => [each.config.id, each]))
  const handles = config.delegation_bot_ids.map((id) => `@${byId.get(id)?.config.handle ?? id}`)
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
    { id: 'app', icon: Cpu, label: 'App and model', value: config.backend ? runtime : `${appName}, ${run.modelName}` },
    { id: 'routines', icon: Repeat, label: 'Routines', value: working ? `${working} on` : summarizeBotSchedule(parseBotSchedule(config.look_around_cron)) },
    { id: 'files', icon: Files, label: 'Files', value: '' },
    { id: 'instructions', icon: FileText, label: 'Instructions', value: bot.soul_md.trim() ? '' : 'None yet' },
    { id: 'memory', icon: Brain, label: 'Memory', value: config.memory_mode === 'harness_native' ? memoryModeLabel(config.memory_mode) : '' },
    { id: 'connections', icon: Plugs, label: 'Connections', value: connected.map((entry) => connectorLabel(entry.kind)).join(', ') || 'None' },
    { id: 'guard', icon: ShieldCheck, label: 'Safety Guard', value: rules ? words(rules, 'rule') : 'Standard' },
    { id: 'works-in', icon: FolderSimple, label: 'Works in', value: (project ? projectName(project) : null) ?? (config.works_in ? base(config.works_in) : 'Its own folder') },
    { id: 'earlier', icon: ClockCounterClockwise, label: 'Earlier conversations', value: earlier.length + runs.length || '' },
  ]
  const open = rows.find((row) => row.id === section)

  return (
    <>
      <header className="bp-panel-head">
        {open
          ? <button type="button" className="bp-icon" aria-label="Back to the bot" title="Back" onClick={() => onSection(null)}><CaretLeft size={16} aria-hidden="true" /></button>
          : <span className="bp-icon" aria-hidden="true" />}
        <h2>{open?.label ?? ''}</h2>
        <button type="button" className="bp-icon" aria-label="Close" title="Close" onClick={onClose}><X size={16} aria-hidden="true" /></button>
      </header>
      <div className={`bp-panel-body${open ? ' is-section' : ''}`} key={section ?? 'all'}>
        {error && <p className="bp-error" role="alert">{error}</p>}
        {!open && <>
          <div className="bp-ident">
            <button type="button" className="bp-ident-face" aria-label={`Edit ${config.name}`} title="Edit name and face" onClick={() => onEdit('soul')}>
              <BotFace botId={config.id} avatar={config.avatar} dim={config.paused} />
              <span className="bp-ident-edit" aria-hidden="true"><PencilSimple size={12} /></span>
            </button>
            <strong className="pv">{config.name}</strong>
            <span className="bp-ident-sub pv">{config.title || `@${config.handle}`}</span>
            <BotStatus status={status} />
          </div>
          <nav className="bp-nav" aria-label={`About ${config.name}`}>
            {rows.map(({ id, icon: Icon, label, value }) => (
              <button key={id} type="button" onClick={() => onSection(id)}>
                <Icon size={16} aria-hidden="true" /><span>{label}</span><small className="pv">{value}</small><CaretRight size={12} aria-hidden="true" />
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
          onPromoteSuggestion={onPromoteSuggestion} onDismissSuggestion={onDismissSuggestion} onEdit={onEdit} onAutomations={onAutomations} onOpenChat={onOpenChat} />}
        {section === 'files' && <FilesSection chat={chat} onChanges={onChanges} onCanvas={onCanvas} />}
        {section === 'instructions' && <div className="bp-section is-tall">
          <p className="bp-hint">Who it is and how it should work. It reads this at the start of every conversation.</p>
          <Editor value={bot.soul_md} label="Instructions" placeholder="For example: You look after my release notes. Keep them short, and ask before you publish."
            onSave={(text) => onSave({ soul_md: text })} />
        </div>}
        {section === 'memory' && <Memory bot={bot} onSave={onSave} onUndoMemory={onUndoMemory} onEdit={onEdit} />}
        {section === 'connections' && <Connections bot={bot} handles={handles} onEdit={onEdit} />}
        {section === 'guard' && <BotGuard key={config.id} bot={bot} {...guard} />}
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
        </div>}
        {section === 'app' && <div className="bp-section">
          {config.backend
            ? <p className="bp-hint">Runs on {runtime}, which chooses its own model.</p>
            : <>
              <BotRunPickers run={run} value={config} onChange={(patch) => save({ config: patch })} />
              <BotRunNotice run={run} />
              <p className="bp-hint">New conversations and routines use this. An open conversation keeps its own until you change it there.</p>
            </>}
          {(config.isolated_computer || config.backend) && <dl className="bp-facts">
            {config.backend && <div><dt>Permission</dt><dd>{permissionModeLabel(config.permission_mode)}</dd></div>}
            {config.isolated_computer && <div><dt>Computer</dt><dd>Isolated</dd></div>}
          </dl>}
        </div>}
        {section === 'earlier' && <Earlier earlier={earlier} runs={runs} activeId={activeId} onOpenChat={onOpenChat} />}
      </div>
    </>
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
