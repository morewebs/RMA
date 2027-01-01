const REASONS = {
  question: 'Question',
  approval: 'Approval',
  request: 'Waiting',
}

export default function AttentionRowContent({ row }) {
  const { kind, text, count } = row.attention ?? {}
  const prompt = text || (kind === 'approval' ? 'Review action' : 'Open chat to answer')
  return (
    <span className="attention-content">
      <span className="attention-reason">
        {REASONS[kind] ?? REASONS.request}
        {count > 1 && <span className="attention-more-count">
          <span aria-hidden="true"> +{count - 1}</span>
          <span className="attention-a11y">{count - 1} more {count === 2 ? 'request' : 'requests'}</span>
        </span>}
      </span>
      <span className="attention-prompt pv" dir="auto">{prompt}</span>
    </span>
  )
}
