// Plain-English 4-option semantic approval card (plus human-handoff variant)
// and active Conversation Allowances bar for Bot chats.

import { useState } from 'react'
import {
  CheckCircle,
  LockKey,
  ShieldCheck,
  ShieldWarning,
  X,
} from '@phosphor-icons/react'
import { errorCopy } from './error-copy.js'
import { useConsole } from './state/console.jsx'
import './BotSurfaces.css'

// ---- Pure helpers (tested directly in src/bot-surfaces.test.js) ----

export const SEMANTIC_ACTION_LABELS = {
  payment: 'Payment',
  credential_or_security: 'Password or security change',
  delete_or_archive: 'Delete or archive',
  send_external: 'Send to people',
  share_access: 'Share access',
  post_or_publish: 'Post or publish',
}

export function semanticActionLabel(kind) {
  if (!kind) return 'Action approval'
  const key = String(kind).trim().toLowerCase()
  return SEMANTIC_ACTION_LABELS[key] ?? 'Action approval'
}

export function semanticActionTone(kind) {
  const key = String(kind ?? '').trim().toLowerCase()
  if (key === 'payment' || key === 'credential_or_security' || key === 'delete_or_archive') {
    return 'danger'
  }
  if (key === 'send_external' || key === 'share_access' || key === 'post_or_publish') {
    return 'accent'
  }
  return 'muted'
}

/**
 * Returns the exact plain-English decision buttons for an approval card.
 * High-risk website password/2FA handoff prompts offer only the 2-button
 * human handoff choices. An approval that can only be given once leaves out the
 * two lasting ones. One with no action kind (every Extra Vigilant ask) cannot
 * hold past this chat, so it leaves out "Always allow". All others offer the 4
 * scoped choices.
 */
export function approvalOptionsFor(approval) {
  if (approval?.handoff_only === true) {
    return [
      { id: 'did_it_myself', label: 'I did it myself', tone: 'primary' },
      { id: 'deny', label: "Don't do it", tone: 'danger' },
    ]
  }
  const lasting = approval?.once_only === true ? [] : [
    { id: 'allow_conversation', label: 'Allow for this chat', tone: 'default' },
    ...(approval?.action_kind ? [{ id: 'always_allow', label: 'Always allow', tone: 'default' }] : []),
  ]
  return [
    { id: 'allow_once', label: 'Allow once', tone: 'primary' },
    ...lasting,
    { id: 'deny', label: 'Deny', tone: 'danger' },
  ]
}

/**
 * Formats an approval's target into clean plain English (never a raw JSON dump).
 */
export function formatApprovalTarget(approval) {
  const raw = String(approval?.summary ?? '').trim()
  if (raw && !raw.startsWith('{') && !raw.startsWith('[')) {
    return raw
  }
  if (raw) {
    try {
      const parsed = JSON.parse(raw)
      if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) {
        const picked = ['target', 'title', 'url', 'to', 'recipient', 'path', 'command', 'description']
          .map((k) => (typeof parsed[k] === 'string' && parsed[k].trim() ? parsed[k].trim() : null))
          .filter(Boolean)
        if (picked.length > 0) return picked.slice(0, 2).join(' - ')
      }
    } catch {
      /* fall through to readable fallback */
    }
  }
  const tool = String(approval?.tool_name ?? '').trim()
  const label = semanticActionLabel(approval?.action_kind)
  if (tool) {
    const readableTool = tool.replace(/[_-]+/g, ' ').trim()
    return `${label}: ${readableTool}`
  }
  return `${label} requested by this Bot.`
}

export function formatGrantLabel(grant) {
  if (!grant) return 'Allowed action'
  const kindLabel = grant.action_kind ? semanticActionLabel(grant.action_kind) : null
  const toolLabel = String(grant.tool_name ?? '')
    .replace(/[_-]+/g, ' ')
    .trim()
  if (kindLabel && toolLabel) return `${kindLabel} - ${toolLabel}`
  return kindLabel || toolLabel || 'Allowed for this chat'
}

export function approvalDecisionStatusCopy(status) {
  switch (String(status ?? '').toLowerCase()) {
    case 'allowed':
    case 'allow_once':
      return 'Allowed'
    case 'allow_conversation':
      return 'Allowed for this chat'
    case 'always_allow':
      return 'Always allowed'
    case 'did_it_myself':
      return 'Completed by you'
    case 'used':
      return 'Allowed and done'
    case 'withdrawn':
      return 'No longer needed'
    case 'denied':
    case 'deny':
      return 'Denied'
    default:
      return 'Pending'
  }
}

/**
 * What the chat shows once a decision was saved. The daemon tells the chat of
 * it, unless it is an older one: then the user can have the Bot carry on. A
 * call that has run meanwhile is not to be made again.
 */
export function afterApprovalDecision(resolved, decisionId) {
  if (resolved?.status === 'used') {
    return { carryOn: false, note: 'This call had already run.' }
  }
  return { carryOn: decisionId !== 'deny' && !resolved?.tells_chat, note: null }
}

// ---- React component ----

export default function ApprovalCard({
  approval = null,
  api = null,
  botName = '',
  disabled = false,
  onDecided = null,
} = {}) {
  const consoleState = useConsole()
  const clientApi = api ?? consoleState?.api ?? null
  const [busyChoice, setBusyChoice] = useState(null)
  const [error, setError] = useState(null)

  if (!approval) return null

  const options = approvalOptionsFor(approval)
  const kindLabel = semanticActionLabel(approval.action_kind)
  const tone = semanticActionTone(approval.action_kind)
  const summary = formatApprovalTarget(approval)
  const isPending = !approval.status || approval.status === 'pending'
  const isHandoff = approval.handoff_only === true

  const submitDecision = async (decisionId) => {
    if (disabled || busyChoice || !isPending) return
    setBusyChoice(decisionId)
    setError(null)
    try {
      let resolved = {
        ...approval,
        status: decisionId === 'deny' ? 'denied' : decisionId === 'did_it_myself' ? 'did_it_myself' : 'allowed',
      }
      if (clientApi?.ready && typeof clientApi.call === 'function') {
        const res = await clientApi.call(
          'POST',
          `/approvals/${encodeURIComponent(approval.id)}/decide`,
          { decision: decisionId },
        )
        if (res?.approval) resolved = { ...res.approval, tells_chat: res.tells_chat === true }
      }
      onDecided?.(resolved, decisionId)
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setBusyChoice(null)
    }
  }

  return (
    <section
      className={`bs-approval-card bs-approval-card--${tone}${isPending ? ' is-pending' : ' is-settled'}`}
      aria-label={`Approval request: ${kindLabel}`}
    >
      <header className="bs-approval-head">
        <div className="bs-approval-badges">
          <span className={`bs-badge bs-badge--${tone}`}>
            {isHandoff ? (
              <LockKey size={12} aria-hidden="true" />
            ) : (
              <ShieldWarning size={12} aria-hidden="true" />
            )}
            {kindLabel}
          </span>
          {botName && <span className="bs-muted-tag pv">{botName}</span>}
          {isHandoff && <span className="bs-badge bs-badge--muted">You handle this step</span>}
        </div>
        <span className="bs-approval-status" role="status">
          {isPending ? 'Waiting on you' : approvalDecisionStatusCopy(approval.status)}
        </span>
      </header>

      <p className="bs-approval-summary pv">{summary}</p>

      {isHandoff && isPending && (
        <p className="bs-approval-hint">
          Passwords, 2FA, and security forms stay in your hands. Finish the step directly, then let the Bot know.
        </p>
      )}

      {isPending ? (
        <div className="bs-approval-actions" role="group" aria-label="Approval decision">
          {options.map((option) => (
            <button
              key={option.id}
              type="button"
              className={`bs-btn bs-btn--sm${option.tone === 'primary' ? ' bs-btn--primary' : option.tone === 'danger' ? ' bs-btn--danger' : ''}`}
              disabled={disabled || Boolean(busyChoice)}
              aria-busy={busyChoice === option.id}
              onClick={() => submitDecision(option.id)}
            >
              {busyChoice === option.id ? 'Saving...' : option.label}
            </button>
          ))}
        </div>
      ) : (
        <div className="bs-approval-settled">
          <CheckCircle size={14} aria-hidden="true" />
          <span>{approvalDecisionStatusCopy(approval.status)}</span>
        </div>
      )}

      {error && (
        <p className="bs-inline-error" role="alert">
          {error}
        </p>
      )}
    </section>
  )
}

export function ConversationAllowancesBar({
  grants = [],
  api = null,
  sessionId = null,
  disabled = false,
  onRevoked = null,
} = {}) {
  const consoleState = useConsole()
  const clientApi = api ?? consoleState?.api ?? null
  const [revokingId, setRevokingId] = useState(null)
  const [error, setError] = useState(null)

  const visibleGrants = Array.isArray(grants)
    ? grants.filter((g) => g && g.id && (!sessionId || !g.session_id || g.session_id === sessionId))
    : []

  if (visibleGrants.length === 0) return null

  const revokeGrant = async (grant) => {
    if (disabled || revokingId) return
    setRevokingId(grant.id)
    setError(null)
    try {
      if (clientApi?.ready && typeof clientApi.call === 'function') {
        await clientApi.call('DELETE', `/conversation-grants/${encodeURIComponent(grant.id)}`)
      }
      onRevoked?.(grant.id)
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setRevokingId(null)
    }
  }

  return (
    <div className="bs-allowances-bar" role="region" aria-label="Allowed for this chat">
      <div className="bs-allowances-head">
        <ShieldCheck size={14} aria-hidden="true" />
        <span>Allowed for this chat</span>
        <span className="bs-count">{visibleGrants.length}</span>
      </div>
      <div className="bs-allowances-list">
        {visibleGrants.map((grant) => (
          <span key={grant.id} className="bs-allowance-chip">
            <span className="bs-allowance-label pv">{formatGrantLabel(grant)}</span>
            <button
              type="button"
              className="bs-allowance-off"
              disabled={disabled || revokingId === grant.id}
              onClick={() => revokeGrant(grant)}
              aria-label={`Turn off ${formatGrantLabel(grant)}`}
            >
              <X size={11} aria-hidden="true" />
              {revokingId === grant.id ? 'Turning off...' : 'Turn off'}
            </button>
          </span>
        ))}
      </div>
      {error && (
        <p className="bs-inline-error" role="alert">
          {error}
        </p>
      )}
    </div>
  )
}
