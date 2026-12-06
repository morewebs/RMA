import { ChatDots, Circle, Cloud, PushPin, ShieldCheck } from '@phosphor-icons/react'
import { HarnessMark } from './brand-marks.jsx'

const REASONS = {
  question: { label: 'Question', fallback: 'Open the chat to answer', Icon: ChatDots },
  approval: { label: 'Approval', fallback: 'Review the requested action', Icon: ShieldCheck },
  request: { label: 'Waiting', fallback: 'Open the chat for details', Icon: Circle },
}

// This is navigation, never an answer or an approval. The conversation is
// where the App's full request, context, and choices can be reviewed.
export default function AttentionRowContent({ row, pinned, synced, onRename }) {
  const { kind, text, count } = row.attention
  const { label, fallback, Icon } = REASONS[kind] ?? REASONS.request
  return (
    <span className="attention-content">
      <span className="attention-reason">
        <Icon size={14} aria-hidden="true" />
        {label}
        {count > 1 && <span className="attention-more-count">
          <span aria-hidden="true">+{count - 1}</span>
          <span className="attention-a11y">{count - 1} more {count === 2 ? 'request' : 'requests'}</span>
        </span>}
      </span>
      <span className={`attention-prompt${text ? ' pv' : ''}`}>{text || fallback}</span>
      <span className="attention-chat">
        {row.harness && <HarnessMark harness={row.harness} size={14} />}
        <span className="attention-title pv" onDoubleClick={onRename}>{row.title}</span>
        {synced && <Cloud size={11} aria-label="Syncs to your devices" />}
        {pinned && <PushPin size={11} weight="fill" aria-label="Pinned" />}
      </span>
      {row.device && <span className="attention-device pv">{row.device}</span>}
    </span>
  )
}
