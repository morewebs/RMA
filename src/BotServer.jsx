// A bot whose agent runs on a server of its own instead of in an App here:
// where it is, what it was made with, and how to sign in to it.

import { useEffect, useState } from 'react'
import { Globe } from '@phosphor-icons/react'
import { PanelField, PanelFold, PanelFoot, PanelPick, submitted, useSaving } from './bot-panel-parts.jsx'
import { AGUI_FRAMEWORK_PRESETS, normalizeBackend, slugifyBotId, validateBackend, validateKeychainRef } from './bots.js'
import { errorCopy } from './error-copy.js'

const KINDS = AGUI_FRAMEWORK_PRESETS.map(({ id, label }) => ({ id, name: label }))

function drafted(backend) {
  const mastra = backend?.kind === 'remote_mastra'
  return {
    framework: mastra ? 'mastra' : backend?.framework || 'langgraph',
    address: (mastra ? backend.base_url : backend?.endpoint) ?? '',
    agent: mastra ? backend.agent_id ?? '' : '',
    ref: backend?.auth_header_secret_ref ?? '',
  }
}

function written({ framework, address, agent, ref }, before) {
  const auth = ref.trim() ? { auth_header_secret_ref: ref.trim() } : {}
  return normalizeBackend(framework === 'mastra' && agent.trim()
    ? { kind: 'remote_mastra', base_url: address, agent_id: agent, ...auth }
    : { kind: 'remote_ag_ui', endpoint: address, framework, callback_token_sha256: before?.callback_token_sha256, ...auth })
}

export default function BotServer({ bot, vault, onTest, onSave, onDone }) {
  const { config } = bot
  const [draft, setDraft] = useState(() => drafted(config.backend))
  const [header, setHeader] = useState('')
  const [stored, setStored] = useState(() => new Set())
  const [test, setTest] = useState(null)
  const saving = useSaving()
  useEffect(() => {
    let gone = false
    vault.list().then((res) => { if (!gone) setStored(new Set(res?.refs ?? [])) }, () => {})
    return () => { gone = true }
  }, [vault])
  const change = (patch) => {
    saving.setError(null)
    setTest(null)
    setDraft({ ...draft, ...patch })
  }
  const kept = Boolean(draft.ref.trim())
  const changed = !config.backend || Boolean(header) || JSON.stringify(draft) !== JSON.stringify(drafted(config.backend))

  const save = async () => {
    const ref = draft.ref.trim() || (header ? `openremote/bots/${slugifyBotId(config.id)}/agui-auth` : '')
    const wrong = (ref && validateKeychainRef('sign-in', ref)) || validateBackend(written({ ...draft, ref }, config.backend))
    if (wrong) return saving.setError(wrong)
    return await saving.run(async () => {
      if (header) await vault.set(ref, header)
      await onSave({ config: { backend: written({ ...draft, ref }, config.backend) } })
    }) && onDone()
  }
  const check = async () => {
    setTest({ busy: true })
    const mastra = draft.framework === 'mastra' && draft.agent.trim()
    try {
      const res = await onTest({
        endpoint: draft.address, framework: draft.framework,
        ...(mastra ? { base_url: draft.address, agent_id: draft.agent } : {}),
        auth_header: header || undefined, auth_header_secret_ref: draft.ref.trim() || undefined,
      })
      const took = typeof res?.latency_ms === 'number' ? ` (${res.latency_ms} ms)` : ''
      setTest(res?.ok ? { ok: true, text: `${res.message || 'It answers.'}${took}` } : { ok: false, text: res?.error || res?.message || 'It did not answer.' })
    } catch (err) {
      setTest({ ok: false, text: errorCopy(err) })
    }
  }

  return (
    <form className="bp-section bp-form" onSubmit={submitted(save)}>
      <p className="bp-hint">For an agent you already run somewhere. It has to speak AG-UI, or Mastra&apos;s own API. It chooses its own model.</p>
      <PanelPick label="Made with" value={draft.framework} items={KINDS} picker="bot-framework" icon={<Globe size={15} aria-hidden="true" />}
        onChange={(framework) => change({ framework })} />
      <PanelField label="Address">
        <input type="url" value={draft.address} placeholder="https://agent.example.com/agui" autoComplete="off" spellCheck={false}
          onChange={(event) => change({ address: event.target.value })} />
      </PanelField>
      {draft.framework === 'mastra' && (
        <PanelField label="Agent name in Mastra" note="Leave it empty if the address is an AG-UI one.">
          <input type="text" value={draft.agent} placeholder="research-agent" autoComplete="off" spellCheck={false}
            onChange={(event) => change({ agent: event.target.value })} />
        </PanelField>
      )}
      <PanelField label="Sign-in header (optional)" note="Sent as Authorization. Kept encrypted on this machine and never shown again.">
        <input type="password" value={header} placeholder={kept ? 'Saved. Type a new one to replace it.' : 'Bearer …'} autoComplete="off" spellCheck={false}
          onChange={(event) => { setTest(null); setHeader(event.target.value) }} />
      </PanelField>
      <PanelFold label="Use one that is already saved">
        <PanelField label="Its saved name" note={kept && stored.has(draft.ref.trim()) ? 'Found on this machine.' : 'The name it was saved under. Clear it to send no header.'}>
          <input type="text" value={draft.ref} placeholder={`openremote/bots/${config.id}/agui-auth`} autoComplete="off" spellCheck={false}
            onChange={(event) => change({ ref: event.target.value })} />
        </PanelField>
      </PanelFold>
      <div className="bp-actions">
        <button type="button" className="bt-btn bt-btn--sm" disabled={!draft.address.trim() || test?.busy} onClick={check}>{test?.busy ? 'Testing…' : 'Test connection'}</button>
        <span className={`bp-outcome${test?.ok === false ? ' is-error' : ''}`} role="status">{test?.text}</span>
      </div>
      <PanelFoot saving={saving} changed={changed} onCancel={onDone} label={config.backend ? 'Save' : 'Use this server'} />
    </form>
  )
}
