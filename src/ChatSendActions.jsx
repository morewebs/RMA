import { useHint } from './keyboard.jsx'

// The arrowhead folds flat while the stem widens to become Stop. Both
// outlines use the same vertices so the browser can reverse mid-transition.
const arrow = 'M9 2.5 L15 8.5 L14.3 9.2 L9.5 4.4 L9.5 15.5 L8.5 15.5 L8.5 4.4 L3.7 9.2 L3 8.5 Z'
const stop = 'M9 4 L14 4 L14 6 L14 9 L14 14 L4 14 L4 9 L4 6 L4 4 Z'

function RunGlyph({ running = false }) {
  return (
    <svg width="18" height="18" viewBox="0 0 18 18" fill="currentColor" stroke="currentColor" strokeLinejoin="round" aria-hidden="true">
      <path d={running ? stop : arrow} />
    </svg>
  )
}

export default function ChatSendActions({
  runAction,
  showSend,
  canSend,
  sendLabel,
  sendHint,
  onSend,
  onInterrupt,
}) {
  const interruptHint = useHint('interrupt')
  const showStop = runAction === 'interrupt'
  return (
    <div className="cv-send-actions">
      {showStop && (
        <button
          key={showSend ? 'interrupt' : 'primary'}
          type="button"
          className={`nc-send cv-stop-button${showSend ? ' is-secondary' : ''}`}
          onClick={onInterrupt}
          aria-label="Stop reply"
          title={interruptHint('Stop reply')}
        >
          <RunGlyph running />
        </button>
      )}
      {showSend && (
        <button
          key="primary"
          type="button"
          className="nc-send"
          onClick={onSend}
          disabled={!canSend}
          aria-label={sendLabel}
          title={sendHint}
        >
          <RunGlyph />
        </button>
      )}
    </div>
  )
}
