// Safety Guard for one bot: what is decided for you and in which order, your
// own rules, rules written as a sentence, a way to try an action, and the
// record of what was decided.

import { useEffect, useState } from 'react'
import { ChatText, DownloadSimple, Flask, TrashSimple } from '@phosphor-icons/react'
import Toggle from './Toggle.jsx'
import { PanelField, PanelFold, PanelPick, PanelRow, submitted, useSaving } from './bot-panel-parts.jsx'
import {
  BOUNDARY_ACTIONS, GUARD_ACTIONS, GUARD_PRECEDENCE, GUARD_RULE_KINDS, permissionModeLabel, slugifyBotId,
} from './bots.js'

/// What each kind of action is called on screen.
const ACTIONS = {
  '*': 'Anything', navigate: 'Open a web page', activate: 'Press or submit something', type: 'Type something', read: 'Read a page',
  read_file: 'Read a file', write_file: 'Change a file', list_files: 'List files', download_file: 'Download a file', run_command: 'Run a command',
  mcp_read: 'Read through a tool', mcp_write: 'Act through a tool', other: 'Something else',
}
const ACTION_ITEMS = BOUNDARY_ACTIONS.map((id) => ({ id, name: ACTIONS[id] ?? id }))
const VERDICTS = { allow: 'It goes ahead', deny: 'It is blocked', ask: 'It asks you first', handoff: 'It leaves this to you' }
const LAYERS = {
  boundaries: 'Rules in your own words', safety_guard: 'Safety Guard', semantic_action_kind: 'What kind of action it is', origin_override: 'Where it started',
  session_created_exemption: 'Made in this conversation', extra_vigilant: 'Extra careful', approval: 'Your earlier answer',
}
const OUTCOMES = { deny: 'blocked', forbid: 'blocked', allow: 'fine', permit: 'fine', pass: 'fine', always_ask: 'asks you', ask: 'asks you', handoff: 'yours to do', allow_via_grant: 'you allowed it' }

function downloadCsv(filename, csv) {
  const link = document.createElement('a')
  link.href = `data:text/csv;charset=utf-8,${encodeURIComponent(csv)}`
  link.download = filename
  document.body.appendChild(link)
  link.click()
  link.remove()
}

function RuleList({ rules, busy, onRemove }) {
  return (
    <ul className="bp-items bp-rules">
      {rules.map(({ id, tone, verdict, text, detail }) => (
        <li key={id}>
          <span><b className="pv">{text}</b><small><i data-tone={tone}>{verdict}</i>{detail && ` · ${detail}`}</small></span>
          <button type="button" className="bp-icon" disabled={busy} aria-label={`Remove the rule ${text}`} title="Remove" onClick={() => onRemove(id)}><TrashSimple size={14} aria-hidden="true" /></button>
        </li>
      ))}
    </ul>
  )
}

function OwnRules({ bot, onSave }) {
  const rules = bot.guard_rules ?? []
  const [kind, setKind] = useState('deny')
  const [pattern, setPattern] = useState('')
  const [tool, setTool] = useState('')
  const saving = useSaving()
  const add = async () => {
    const text = pattern.trim()
    if (!text) return
    const base = slugifyBotId(`${kind}-${text}`)
    const taken = new Set(rules.map((rule) => rule.id))
    let id = base
    for (let n = 2; taken.has(id); n += 1) id = `${base}-${n}`
    const rule = { id, kind, pattern: text, match_mode: 'auto', ...(tool.trim() ? { tool: tool.trim() } : {}) }
    if (await saving.run(() => onSave(bot.config.id, [...rules, rule]))) { setPattern(''); setTool('') }
  }
  return <>
    <h3>Your rules for {bot.config.name}</h3>
    {rules.length > 0 && <RuleList busy={saving.busy} onRemove={(id) => saving.run(() => onSave(bot.config.id, rules.filter((rule) => rule.id !== id)))}
      rules={rules.map((rule) => ({
        id: rule.id, text: rule.pattern, detail: rule.tool ? `only with ${rule.tool}` : null,
        ...(rule.kind === 'deny' ? { verdict: 'Never', tone: 'danger' } : { verdict: 'Allow', tone: 'ok' }),
      }))} />}
    <form className="bp-form bp-guard-form" onSubmit={submitted(add)}>
      <div className="bp-choice" role="radiogroup" aria-label="What the rule does">
        {GUARD_RULE_KINDS.map((each) => (
          <button key={each.id} type="button" role="radio" aria-checked={kind === each.id} onClick={() => setKind(each.id)}>{each.label}</button>
        ))}
      </div>
      <PanelField label={kind === 'deny' ? 'Never let it do anything with' : 'Let it do anything with'} note="A word, a name or an address. * stands for anything.">
        <input type="text" value={pattern} placeholder={kind === 'deny' ? '*.env' : '@release-notes'} autoComplete="off" spellCheck={false} onChange={(event) => { saving.setError(null); setPattern(event.target.value) }} />
      </PanelField>
      <PanelFold label="Only with one tool">
        <PanelField label="Tool"><input type="text" value={tool} placeholder="message_bot" autoComplete="off" spellCheck={false} onChange={(event) => setTool(event.target.value)} /></PanelField>
      </PanelFold>
      <div className="bp-form-foot">
        <span role={saving.error ? 'alert' : undefined}>{saving.error}</span>
        <button type="submit" className="bt-btn bt-btn--sm bt-btn--primary" disabled={!pattern.trim() || saving.busy}>{saving.busy ? 'Saving…' : 'Add rule'}</button>
      </div>
    </form>
  </>
}

function Sentences({ bot, onList, onSave, onRead }) {
  const [rules, setRules] = useState(null)
  const [text, setText] = useState('')
  const [reading, setReading] = useState(null)
  const saving = useSaving()
  const { setError } = saving
  useEffect(() => {
    let gone = false
    onList().then((res) => { if (!gone) setRules(res?.boundaries ?? []) }, (err) => { if (!gone) { setRules([]); setError(err?.message ?? 'Your rules could not be read.') } })
    return () => { gone = true }
  }, [onList, setError])
  const keep = (next) => saving.run(async () => {
    const res = await onSave(next)
    setRules(res?.boundaries ?? next)
  })
  const read = () => text.trim() && saving.run(async () => {
    const rule = (await onRead(text.trim()))?.rule
    if (rule) setReading({ ...rule, bot_id: rule.bot_id ?? bot.config.id })
  })
  const add = async () => { if (await keep([...rules, reading])) { setReading(null); setText('') } }
  const said = (rule) => [
    ACTIONS[rule.action] ?? rule.action, rule.host_pattern && `on ${rule.host_pattern}`, rule.path_pattern && `in ${rule.path_pattern}`,
    rule.tool_pattern && `with ${rule.tool_pattern}`, rule.initiator_not_person && 'when it works on its own', rule.dry_run && 'only noted, not enforced',
    rule.bot_id !== bot.config.id && (rule.bot_id ? `for ${rule.bot_id}` : 'for every bot'),
  ].filter(Boolean).join(', ')
  return (
    <div className="bp-section bp-form">
      <p className="bp-hint">Write what {bot.config.name} may never do. RMA shows you how it reads the sentence before you keep it.</p>
      <form className="bp-form bp-guard-form" onSubmit={submitted(read)}>
        <PanelField label="Your rule">
          <textarea rows={2} value={text} placeholder="Never run shell commands in a routine" onChange={(event) => { setError(null); setText(event.target.value); setReading(null) }}
            onKeyDown={(event) => { if (event.key === 'Enter' && !event.shiftKey && !event.nativeEvent.isComposing) { event.preventDefault(); void read() } }} />
        </PanelField>
        {reading ? (
          <div className="bp-found">
            <strong>{reading.effect === 'forbid' ? 'Never' : 'Allow'}: {said(reading)}</strong>
            {reading.cedar_text && <PanelFold label="Show the exact rule"><pre>{reading.cedar_text}</pre></PanelFold>}
          </div>
        ) : null}
        <div className="bp-form-foot">
          <span role={saving.error ? 'alert' : undefined}>{saving.error}</span>
          {reading && <button type="button" className="bt-btn bt-btn--sm" onClick={() => setReading(null)}>Cancel</button>}
          {reading
            ? <button type="button" className="bt-btn bt-btn--sm bt-btn--primary" disabled={saving.busy || !rules} onClick={add}>Keep it</button>
            : <button type="submit" className="bt-btn bt-btn--sm bt-btn--primary" disabled={saving.busy || !text.trim()}>{saving.busy ? 'Reading…' : 'Read it'}</button>}
        </div>
      </form>
      {rules?.length > 0 && <>
        <h4>Kept rules</h4>
        <RuleList busy={saving.busy} onRemove={(id) => keep(rules.filter((rule) => rule.id !== id))}
          rules={rules.map((rule) => ({ id: rule.id, text: rule.name, detail: said(rule), ...(rule.effect === 'forbid' ? { verdict: 'Never', tone: 'danger' } : { verdict: 'Allow', tone: 'ok' }) }))} />
      </>}
    </div>
  )
}

function TryIt({ bot, onCheck }) {
  const [form, setForm] = useState({ action: 'run_command', tool: 'bash', target: '', host: '', alone: false })
  const [answer, setAnswer] = useState(null)
  const saving = useSaving()
  const change = (patch) => { saving.setError(null); setAnswer(null); setForm({ ...form, ...patch }) }
  const check = () => form.tool.trim() && saving.run(async () => {
    const res = await onCheck({
      session_id: 'what-if-preview', bot_id: bot.config.id, actor_id: 'local', action: form.action, tool_name: form.tool.trim(),
      command_or_target: form.target.trim(), host: form.host.trim() || null, initiator_kind: form.alone ? 'routine' : 'person',
    })
    if (res?.error) throw new Error(res.error)
    setAnswer(res?.result ?? null)
  })
  const verdict = answer?.final_verdict
  return (
    <form className="bp-section bp-form" onSubmit={submitted(check)}>
      <p className="bp-hint">See what would happen. Nothing runs.</p>
      <PanelPick label="What it does" value={form.action} items={ACTION_ITEMS} picker="bot-whatif-action" onChange={(action) => change({ action })} />
      <PanelField label="With what">
        <input type="text" value={form.target} placeholder="git push --force origin main" autoComplete="off" spellCheck={false} onChange={(event) => change({ target: event.target.value })} />
      </PanelField>
      <PanelFold label="More about it">
        <PanelField label="Tool"><input type="text" value={form.tool} placeholder="bash" autoComplete="off" spellCheck={false} onChange={(event) => change({ tool: event.target.value })} /></PanelField>
        <PanelField label="Website"><input type="text" value={form.host} placeholder="api.stripe.com" autoComplete="off" spellCheck={false} onChange={(event) => change({ host: event.target.value })} /></PanelField>
      </PanelFold>
      <div className="bp-switch-row"><span>In a routine, with nobody there</span><Toggle checked={form.alone} label="In a routine, with nobody there" onChange={() => change({ alone: !form.alone })} /></div>
      <div className="bp-form-foot">
        <span role={saving.error ? 'alert' : undefined}>{saving.error}</span>
        <button type="submit" className="bt-btn bt-btn--sm bt-btn--primary" disabled={!form.tool.trim() || saving.busy}>{saving.busy ? 'Checking…' : 'Try it'}</button>
      </div>
      <div className="bp-verdict" role="status">
        {verdict && <>
          <strong data-tone={verdict.verdict === 'allow' ? 'ok' : verdict.verdict === 'deny' ? 'danger' : 'accent'}>{VERDICTS[verdict.verdict] ?? VERDICTS.ask}</strong>
          <p>{verdict.reason}</p>
          {answer.layers?.length > 0 && <PanelFold label="How it was decided">
            <ol>{answer.layers.map((layer, at) => <li key={`${layer.layer}-${at}`}>{LAYERS[layer.layer] ?? layer.layer}: {OUTCOMES[layer.outcome] ?? layer.outcome}<small>{layer.detail}</small></li>)}</ol>
          </PanelFold>}
        </>}
      </div>
    </form>
  )
}

export default function BotGuard({
  bot, view = null, onSection, onSaveGuardRules, onListBoundaries, onSaveBoundaries, onTranslateBoundary, onCheckWhatIf, onExportAuditCsv,
}) {
  const saving = useSaving()
  const [saved, setSaved] = useState(null)
  if (view === 'words') return <Sentences bot={bot} onList={onListBoundaries} onSave={onSaveBoundaries} onRead={onTranslateBoundary} />
  if (view === 'try') return <TryIt bot={bot} onCheck={onCheckWhatIf} />
  const { config } = bot
  const record = () => saving.run(async () => {
    const csv = String((await onExportAuditCsv({ bot_id: config.id }))?.csv ?? '')
    downloadCsv(`rma-audit-${config.id}.csv`, csv)
    const rows = csv.trim() ? csv.trim().split('\n').length - 1 : 0
    setSaved(`Saved ${rows} ${rows === 1 ? 'entry' : 'entries'} as a CSV file.`)
  })
  return (
    <div className="bp-section bp-guard">
      <p className="bp-hint">Watches what {config.name} does with RMA&apos;s own tools: messages, memory, routines and artifacts.
        Files and commands inside its App follow its permission, {permissionModeLabel(config.permission_mode)}.</p>
      <h3>What is decided, from the top</h3>
      <ol className="bp-tiers">
        {GUARD_PRECEDENCE.map((tier) => (
          <li key={tier.id}>
            <b>{tier.label}</b><i data-tone={GUARD_ACTIONS[tier.action].tone}>{GUARD_ACTIONS[tier.action].label}</i>
            <p>{tier.note}</p>
          </li>
        ))}
      </ol>
      <OwnRules bot={bot} onSave={onSaveGuardRules} />
      <h3>More</h3>
      <PanelRow icon={ChatText} step="guard/words" label="Rules in your own words" detail="Write one as a sentence" onClick={() => onSection('guard/words')} />
      <PanelRow icon={Flask} step="guard/try" label="Try an action" detail="See if it would be blocked" onClick={() => onSection('guard/try')} />
      <PanelRow icon={DownloadSimple} label="Download the record" detail={saving.error ?? saved ?? 'Everything decided for this bot, as a CSV file'} onClick={() => !saving.busy && record()} />
    </div>
  )
}
