import { ArrowUp, Stop } from '@phosphor-icons/react'
import { useHint } from './keyboard.jsx'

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
          type="button"
          className={`nc-send cv-stop-button${showSend ? ' is-secondary' : ''}`}
          onClick={onInterrupt}
          aria-label="Stop reply"
          title={interruptHint('Stop reply')}
        >
          <Stop size={16} weight="fill" aria-hidden="true" />
        </button>
      )}
      {showSend && (
        <button
          type="button"
          className="nc-send"
          onClick={onSend}
          disabled={!canSend}
          aria-label={sendLabel}
          title={sendHint}
        >
          <ArrowUp size={18} weight="bold" aria-hidden="true" />
        </button>
      )}
    </div>
  )
}
