// Where a bot can be reached from outside RMA, who may use it there, and which
// other bots it may ask. Each connection opens on its own page.

import { useEffect, useMemo, useState } from 'react'
import { LockSimple, Plus, TrashSimple, X } from '@phosphor-icons/react'
import BotFace from './BotFace.jsx'
import PickerMenu from './PickerMenu.jsx'
import Toggle from './Toggle.jsx'
import { PanelField, PanelFold, PanelFoot, PanelPick, PanelRow, submitted, useSaving } from './bot-panel-parts.jsx'
import {
  CONNECTOR_SPECS, SCHEMA_VERSION, aclOwnerHint, addOwnerIdentity, checkBotAccess, cleanConnector, connectorLabel, connectorSpec, createConnectorAcl,
  parseTokenList, refsOnlyUsedBy, removeConnectorAcl, removeOwnerIdentity, requiresExternalExposureWarning, sanitizeDelegationIds, slugifyBotId, upsertConnectorAcl,
  validateConnector, validateConnectorsConfig, validateKeychainRef,
} from './bots.js'

// Only what the daemon reads is offered. A place saved before that stays in
// sight, so it can be deleted.
const PLACES = CONNECTOR_SPECS.filter((spec) => spec.delivers).map(({ kind, label, summary }) => ({ id: kind, name: label, detail: summary }))
const PLACE_NAMES = PLACES.map(({ id, name }) => ({ id, name }))
const works = (kind) => Boolean(connectorSpec(kind)?.delivers)
const placeName = (kind) => (works(kind) ? connectorLabel(kind) : `${connectorLabel(kind)}, not working yet`)
const listOf = (bot) => bot.connectors?.connectors ?? []
const written = (connectors) => ({ connectors: { version: SCHEMA_VERSION, connectors } })
const joined = (list) => (Array.isArray(list) ? list.join(', ') : '')

/// What a connection is called: a webhook goes by its own name.
export const connectionName = (entry) => (entry.kind === 'webhook' && entry.id ? `Webhook ${entry.id}` : connectorLabel(entry.kind))
const stateOf = (entry) => (!works(entry.kind) ? 'Not working yet' : entry.enabled ? 'On' : 'Off')

/// A list typed with commas, kept as typed until it is saved.
function ListField({ label, value, placeholder, note, onChange }) {
  const [text, setText] = useState(() => joined(value))
  return (
    <PanelField label={label} note={note}>
      <input type="text" value={text} placeholder={placeholder} autoComplete="off" spellCheck={false}
        onChange={(event) => { setText(event.target.value); onChange(parseTokenList(event.target.value)) }} />
    </PanelField>
  )
}

/// A place just picked, with a name no other webhook has.
function openingEntry(kind, taken) {
  const entry = connectorSpec(kind)?.defaults()
  if (entry?.kind !== 'webhook') return entry
  const names = new Set(taken.filter((each) => each.kind === 'webhook').map((each) => each.id))
  for (let n = 2; names.has(entry.id); n += 1) entry.id = `custom-hook-${n}`
  return entry
}

export function BotConnections({ bot, allBots, onSave, onSection }) {
  const { config } = bot
  const entries = listOf(bot)
  const [opener, setOpener] = useState(null)
  const saving = useSaving()
  const reachable = entries.some((entry) => entry.enabled && works(entry.kind))
  const open = requiresExternalExposureWarning(config.permission_mode) && reachable
  const asks = sanitizeDelegationIds(config.delegation_bot_ids, config.id)
  const others = allBots.filter((each) => each.config.id !== config.id && each.config.deleted_at == null && (each.config.enabled !== false || asks.includes(each.config.id)))
  const switchEntry = (at) => saving.run(() => onSave(written(entries.map((entry, n) => (n === at ? { ...entry, enabled: !entry.enabled } : entry)))))
  const switchBot = (id) => saving.run(() => onSave({ config: {
    delegation_bot_ids: asks.includes(id) ? asks.filter((each) => each !== id) : [...asks, id],
  } }))
  const people = [...(bot.acl?.owner_identities ?? []), ...(bot.acl?.rules ?? [])].filter((each) => works(each.connector)).length
  return (
    <div className="bp-section">
      {saving.error && <p className="bp-error" role="alert">{saving.error}</p>}
      {open && <p className="bp-notice">Its permission is Bypass permissions, so whoever may use it from outside can do a lot here. Check who that is below.</p>}
      {!reachable && <p className="bp-hint">Nothing outside RMA can reach {config.name}.</p>}
      {entries.length > 0 && (
        <ul className="bp-items">
          {entries.map((entry, at) => (
            <li key={`${entry.kind}-${at}`}>
              <button type="button" data-step={`connections/${at}`} onClick={() => onSection(`connections/${at}`)}><span><b>{connectionName(entry)}</b><small>{stateOf(entry)}</small></span></button>
              {works(entry.kind) && <Toggle checked={entry.enabled} disabled={saving.busy} label={`${connectionName(entry)} connection`} onChange={() => switchEntry(at)} />}
            </li>
          ))}
        </ul>
      )}
      {PLACES.length === 1
        ? <button type="button" className="bt-btn bt-btn--sm" onClick={() => onSection(`connections/add-${PLACES[0].id}`)}><Plus size={12} aria-hidden="true" />Add a {PLACES[0].name.toLowerCase()}</button>
        : <button type="button" className="bt-btn bt-btn--sm" data-picker="bot-add-connector" aria-haspopup="listbox" aria-expanded={Boolean(opener)}
            onClick={(event) => setOpener(opener ? null : event.currentTarget)}><Plus size={12} aria-hidden="true" />Add a connection</button>}
      {opener && <PickerMenu label="Add a connection" portal wide hideSearch opener={opener} items={PLACES} onClose={() => setOpener(null)}
        onChoose={(kind) => { setOpener(null); onSection(`connections/add-${kind}`) }} />}
      <PanelRow icon={LockSimple} label="Who may use it" step="connections/who" detail={people ? 'Only the people and places you listed' : 'Nobody from outside yet'} onClick={() => onSection('connections/who')} />
      <h4>Bots it can ask for help</h4>
      {others.length > 0 ? (
        <ul className="bp-items">
          {others.map(({ config: other }) => (
            <li key={other.id}>
              <span className="bp-item-bot"><BotFace botId={other.id} avatar={other.avatar} /><span><b className="pv">{other.name}</b><small>@{other.handle}</small></span></span>
              <Toggle checked={asks.includes(other.id)} disabled={saving.busy} label={`Can ask ${other.name}`} onChange={() => switchBot(other.id)} />
            </li>
          ))}
        </ul>
      ) : <p className="bp-hint">You have no other bots.</p>}
    </div>
  )
}

/// A connection saved for a place RMA does not read. It can only be deleted,
/// and what it kept on this machine goes with it unless something else uses it.
function DeadConnection({ bot, at, allBots, entry, vault, onSave, onDone }) {
  const saving = useSaving()
  const refs = refsOnlyUsedBy(allBots, bot.config.id, at)
  const remove = async () => {
    const done = await saving.run(async () => {
      // The secret first: if that fails, the connection is still here to retry.
      for (const ref of refs) await vault.remove(ref)
      await onSave(written(listOf(bot).filter((_, n) => n !== at)))
    })
    if (done) onDone()
  }
  return (
    <div className="bp-section bp-form">
      <p className="bp-notice">{connectorLabel(entry.kind)} is not working yet. RMA kept these details, but nothing from there reaches {bot.config.name}.</p>
      {saving.error && <p className="bp-error" role="alert">{saving.error}</p>}
      <button type="button" className="bp-remove" disabled={saving.busy} onClick={remove}><TrashSimple size={14} aria-hidden="true" />{refs.length ? 'Delete it and its saved secret' : 'Delete it'}</button>
    </div>
  )
}

export function BotConnection(props) {
  const { bot, at } = props
  const entry = at.startsWith('add-') ? null : listOf(bot)[Number(at)]
  if (entry && !works(entry.kind)) return <DeadConnection {...props} at={Number(at)} entry={entry} />
  if (!entry && !(at.startsWith('add-') && works(at.slice(4)))) return <div className="bp-section"><p className="bp-hint">This connection is gone.</p></div>
  return <ConnectionForm {...props} />
}

function ConnectionForm({ bot, at, vault, onSave, onDone }) {
  const entries = listOf(bot)
  const isNew = at.startsWith('add-')
  const before = isNew ? null : entries[Number(at)]
  const [draft, setDraft] = useState(() => (isNew ? openingEntry(at.slice(4), entries) : before))
  const [secrets, setSecrets] = useState({})
  const [stored, setStored] = useState(() => new Set())
  const saving = useSaving()
  useEffect(() => {
    let gone = false
    vault.list().then((res) => { if (!gone) setStored(new Set(res?.refs ?? [])) }, () => {})
    return () => { gone = true }
  }, [vault])
  const spec = connectorSpec(draft?.kind)
  const change = (patch) => { saving.setError(null); setDraft({ ...draft, ...patch }) }
  const changed = isNew || Object.values(secrets).some(Boolean) || JSON.stringify(cleanConnector(draft)) !== JSON.stringify(cleanConnector(before))
  const usual = (key) => `openremote/bots/${slugifyBotId(bot.config.id)}/${spec.kind}${spec.kind === 'webhook' ? `-${draft.id}` : ''}-${key.replace(/_ref$/, '')}`
  const save = () => {
    const next = { ...draft }
    for (const { key, label, required } of spec.refFields) {
      if (secrets[key] && !next[key]?.trim()) next[key] = usual(key)
      if (required && !next[key]?.trim()) return saving.setError(`Paste the ${label.toLowerCase()}.`)
      const wrong = next[key]?.trim() && validateKeychainRef(label, next[key])
      if (wrong) return saving.setError(wrong)
    }
    const entry = cleanConnector(next)
    const all = isNew ? [...entries, entry] : entries.map((each, n) => (n === Number(at) ? entry : each))
    const wrong = validateConnector(entry) ?? validateConnectorsConfig({ connectors: all })
    if (wrong) return saving.setError(wrong)
    return saving.run(async () => {
      for (const { key } of spec.refFields) if (secrets[key]) await vault.set(entry[key], secrets[key])
      await onSave(written(all))
    }).then((done) => done && onDone())
  }
  const forget = (key) => saving.run(async () => {
    await vault.remove(draft[key].trim())
    setStored((now) => new Set([...now].filter((ref) => ref !== draft[key].trim())))
  })
  const remove = async () => { if (await saving.run(() => onSave(written(entries.filter((_, n) => n !== Number(at)))))) onDone() }
  return (
    <form className="bp-section bp-form" onSubmit={submitted(save)}>
      {draft.kind === 'webhook' && (
        <PanelField label="Name" note="Part of its address, so small letters, digits and dashes.">
          <input type="text" value={draft.id ?? ''} placeholder="ci-alerts" autoComplete="off" spellCheck={false} onChange={(event) => change({ id: event.target.value.toLowerCase() })} />
        </PanelField>
      )}
      {spec.refFields.map(({ key, label, required }) => {
        const ref = draft[key]?.trim() ?? ''
        return (
          <div className="bp-secret" key={key}>
            <PanelField label={required ? label : `${label} (optional)`} note={ref ? null : 'Kept encrypted on this machine and never shown again.'}>
              <input type="password" value={secrets[key] ?? ''} placeholder={ref ? 'Saved. Type a new one to replace it.' : 'Paste it here'} autoComplete="off" spellCheck={false}
                onChange={(event) => { saving.setError(null); setSecrets({ ...secrets, [key]: event.target.value }) }} />
            </PanelField>
            <PanelFold label="Use one that is already saved">
              <PanelField label="Its saved name" note={ref && stored.has(ref) ? 'Found on this machine.' : ref ? 'Not found on this machine.' : 'The name it was saved under.'}>
                <input type="text" value={draft[key] ?? ''} placeholder={usual(key)} autoComplete="off" spellCheck={false} onChange={(event) => change({ [key]: event.target.value })} />
              </PanelField>
              {stored.has(ref) && <button type="button" className="bt-btn bt-btn--sm bt-btn--danger" disabled={saving.busy} onClick={() => forget(key)}>Delete it from this machine</button>}
            </PanelFold>
          </div>
        )
      })}
      <ListField label="What wakes it" value={draft.event_filters} placeholder="deploy, check_run" note="Separate them with commas. Empty means any." onChange={(list) => change({ event_filters: list })} />
      <PanelFoot saving={saving} changed={changed} onCancel={onDone} label={isNew ? 'Connect' : 'Save'} />
      {!isNew && <button type="button" className="bp-remove" disabled={saving.busy} onClick={remove}><TrashSimple size={14} aria-hidden="true" />Remove this connection</button>}
    </form>
  )
}

const REFUSED = {
  empty_requester: 'Type who is asking.',
  no_connector_rule: 'No. Nobody is listed for this place.',
  explicitly_denied: 'No. This person is blocked.',
  channel_not_allowed: 'No. Not from there.',
  event_not_allowed: 'No. Not for that.',
  requester_not_allowed: 'No. This person is not listed.',
}

export function BotAccess({ bot, onSave, onDone }) {
  const saved = bot.acl
  const [acl, setAcl] = useState(saved)
  const [who, setWho] = useState({ place: PLACES[0].id, name: '' })
  const [ask, setAsk] = useState({ connector: PLACES[0].id, requester_id: '', channel_id: '', event: '' })
  const [opener, setOpener] = useState(null)
  const saving = useSaving()
  const change = (next) => { saving.setError(null); setAcl(next) }
  const rules = acl?.rules ?? []
  const people = acl?.owner_identities ?? []
  const free = PLACE_NAMES.filter(({ id }) => !rules.some((rule) => rule.connector === id))
  const answer = useMemo(() => checkBotAccess(acl, { ...ask, channel_id: ask.channel_id.trim() || null, event: ask.event.trim() || null }), [acl, ask])
  // A name typed and not yet added is meant to be added.
  const withTyped = () => (who.name.trim() ? addOwnerIdentity(acl, who.place, who.name) : acl)
  const addPerson = () => { change(withTyped()); setWho({ ...who, name: '' }) }
  const save = async () => { if (await saving.run(() => onSave({ acl: withTyped() }))) onDone() }
  const changed = Boolean(who.name.trim()) || JSON.stringify(acl) !== JSON.stringify(saved)
  return (
    <form className="bp-section bp-form" onSubmit={submitted(save)}>
      <p className="bp-hint">From outside RMA, only the people you list here can use {bot.config.name}. You always can, in RMA.</p>
      <h4>People who may always use it</h4>
      {people.length > 0 && (
        <ul className="bp-items">
          {people.map((entry) => (
            <li key={`${entry.connector}:${entry.requester_id}`}>
              <span><b className="pv">{entry.requester_id}</b><small>{placeName(entry.connector)}</small></span>
              <button type="button" className="bp-icon" aria-label={`Remove ${entry.requester_id}`} title="Remove" onClick={() => change(removeOwnerIdentity(acl, entry.connector, entry.requester_id))}><X size={12} aria-hidden="true" /></button>
            </li>
          ))}
        </ul>
      )}
      {PLACES.length > 1 && <PanelPick label="Where" value={who.place} items={PLACE_NAMES} picker="bot-owner-conn" onChange={(place) => setWho({ ...who, place })} />}
      <PanelField label="Their name in the request">
        <span className="bp-with">
          <input type="text" className="pv" value={who.name} placeholder="@handle or user id" autoComplete="off" spellCheck={false} onChange={(event) => setWho({ ...who, name: event.target.value })}
            onKeyDown={(event) => { if (event.key === 'Enter' && who.name.trim()) { event.preventDefault(); addPerson() } }} />
          <button type="button" className="bt-btn" disabled={!who.name.trim()} onClick={addPerson}>Add</button>
        </span>
      </PanelField>
      <h4>Rules</h4>
      {rules.map((rule) => {
        const patch = (next) => change(upsertConnectorAcl(acl, { ...rule, ...next }))
        const name = placeName(rule.connector)
        return (
          <fieldset className="bp-rule" key={rule.connector}>
            <legend>{name}</legend>
            <button type="button" className="bp-icon" aria-label={`Remove the rules for ${name}`} title="Remove" onClick={() => change(removeConnectorAcl(acl, rule.connector))}><TrashSimple size={14} aria-hidden="true" /></button>
            {works(rule.connector) && <>
            <div className="bp-switch-row"><span>Anyone with the signing secret</span><Toggle checked={Boolean(rule.allow_all_authenticated)} label={`Anyone with the signing secret, ${name}`} onChange={() => patch({ allow_all_authenticated: !rule.allow_all_authenticated })} /></div>
            <ListField label="These people" value={rule.allowed_requesters} placeholder="@alice, @bob" onChange={(list) => patch({ allowed_requesters: list })} />
            <ListField label="Never these people" value={rule.denied_requesters} placeholder="@spam-bot" note="This wins over everything else here." onChange={(list) => patch({ denied_requesters: list })} />
            <ListField label="Only from" value={rule.allowed_channels} placeholder="org/repo" note="Repositories or channels named in the request. Empty means anywhere." onChange={(list) => patch({ allowed_channels: list })} />
            <ListField label="Only for" value={rule.allowed_events} placeholder="pull_request.*, issues.opened" note="Kinds of event. Empty means any." onChange={(list) => patch({ allowed_events: list })} />
            </>}
          </fieldset>
        )
      })}
      {free.length > 0 && (
        <button type="button" className="bt-btn bt-btn--sm" data-picker="bot-add-acl" aria-haspopup={free.length > 1 ? 'listbox' : undefined} aria-expanded={free.length > 1 ? Boolean(opener) : undefined}
          onClick={(event) => (free.length === 1 ? change(upsertConnectorAcl(acl, createConnectorAcl(free[0].id))) : setOpener(opener ? null : event.currentTarget))}><Plus size={12} aria-hidden="true" />{free.length === 1 ? `Add rules for ${free[0].name.toLowerCase()}s` : 'Add rules for a place'}</button>
      )}
      {opener && <PickerMenu label="Add rules for a place" portal hideSearch opener={opener} items={free} onClose={() => setOpener(null)}
        onChoose={(kind) => { setOpener(null); change(upsertConnectorAcl(acl, createConnectorAcl(kind))) }} />}
      <PanelFold label="What others are told">
        <PanelField label="Name they should ask for" note={`They read: “${aclOwnerHint(acl)}”`}>
          <input type="text" className="pv" value={acl?.owner ?? ''} placeholder="Empty says “the bot owner”" autoComplete="off" onChange={(event) => change({ ...acl, owner: event.target.value })} />
        </PanelField>
      </PanelFold>
      <PanelFold label="Try it: may this person use it?">
        {PLACES.length > 1 && <PanelPick label="Where" value={ask.connector} items={PLACE_NAMES} picker="bot-test-conn" onChange={(connector) => setAsk({ ...ask, connector })} />}
        {[['requester_id', 'Who', '@teammate'], ['channel_id', 'From', 'org/repo'], ['event', 'For', 'pull_request.opened']].map(([key, label, placeholder]) => (
          <PanelField key={key} label={label}>
            <input type="text" value={ask[key]} placeholder={placeholder} autoComplete="off" spellCheck={false} onChange={(event) => setAsk({ ...ask, [key]: event.target.value })} />
          </PanelField>
        ))}
        <p className="bp-outcome" role="status" data-allowed={answer.decision === 'allowed' || undefined}>
          {answer.decision === 'allowed' ? 'Yes, this person may use it.' : REFUSED[answer.reason] ?? 'No.'}
        </p>
      </PanelFold>
      <PanelFoot saving={saving} changed={changed} onCancel={onDone} />
    </form>
  )
}
