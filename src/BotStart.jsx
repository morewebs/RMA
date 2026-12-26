// A conversation with nothing in it yet: the face, what to say first, and the
// composer already where it stays. The first message makes the chat, and the
// chat view takes over in the same place.

import { useEffect, useRef, useState } from 'react'
import { AttachmentChips, useAttachInput, useAttachments } from './ComposerAttachments.jsx'
import ChatSendActions from './ChatSendActions.jsx'
import { moveAttachments, removeAttachment, setFocusedComposer } from './attachments.js'
import { BotRunNotice, BotRunPickers, useBotRun } from './BotRun.jsx'
import { outgoing, outgoingOrThrow, takesNoPictures, takesPictures } from './composer-attachments.js'
import { COMPACT_CHAT_VIEW_WIDTH } from './compact-composer.js'
import { composerDrafts } from './composer-drafts.js'
import { advanceComposerDraft } from './composer-insert.js'
import { recoverDraft } from './composer-recovery.js'
import { errorCopy } from './error-copy.js'
import { useCompactComposer, usePhoneLayout } from './phone-layout.js'
import { noteUnanswered, sendOnce } from './send-again.js'
import { useComposerDraft } from './useComposerDraft.js'
import { useComposerGrow } from './use-composer-grow.js'

export default function BotStart({
  composerKey, name, line, face, config, machine = null, starters, disabled = null, cards = null,
  create, onCreated, onRun, focused = true,
}) {
  const phone = usePhoneLayout()
  const viewRef = useRef(null)
  const compact = useCompactComposer(viewRef, COMPACT_CHAT_VIEW_WIDTH, true) || phone
  const run = useBotRun(config, machine)
  const [text, setText, captureDraft] = useComposerDraft(composerKey)
  const attached = useAttachments(composerKey)
  const [sending, setSending] = useState(null)
  const [error, setError] = useState(null)
  const inputRef = useRef(null)
  const tall = useComposerGrow(inputRef, text, true)
  const { appName, remote } = run
  const takesImages = takesPictures(run.app, run.appId)
  const missing = !config.backend && run.trouble?.blocks ? run.trouble.text : null
  const blocked = missing ?? outgoing(text, attached, { images: takesImages, app: appName, remote }).error
  const canSend = Boolean(text.trim() || attached.length) && !sending && !disabled && !blocked
  const attachInput = useAttachInput(composerKey, {
    enabled: takesImages, disabled: Boolean(disabled || sending), onError: setError,
    refuse: takesImages ? null : takesNoPictures(appName), inputRef, setText,
  })

  useEffect(() => {
    if (!focused || phone || disabled) return
    inputRef.current?.focus({ preventScroll: true })
    setFocusedComposer(composerKey)
  }, [composerKey, focused, phone, disabled])

  const send = async (starter = null) => {
    if (starter == null ? !canSend : sending || disabled || missing) return
    const said = (starter ?? text).trim()
    const clearDraft = starter == null ? captureDraft() : null
    const sent = starter == null ? [...attached] : []
    if (starter == null) advanceComposerDraft(composerKey)
    setSending(said || 'Picture')
    setError(null)
    try {
      const payload = outgoingOrThrow(said, sent, { images: takesImages, app: appName, remote })
      const created = await sendOnce(composerKey, [payload.text, payload.attachments], 'create',
        (_way, requestId) => create(payload.text, { attachments: payload.attachments, returnDelivery: true, requestId }))
      created.delivery?.catch((err) => {
        noteUnanswered(created.id, [payload.text.trim(), [], payload.attachments], 'prompt', err)
        recoverDraft(created.id, said, sent)
      })
      for (const item of sent) removeAttachment(composerKey, item.id)
      moveAttachments(composerKey, created.id)
      clearDraft?.()
      // Words typed while the App was starting go on in the chat's composer.
      const rest = composerDrafts.read(composerKey)
      if (starter == null && rest) {
        composerDrafts.write(created.id, rest)
        composerDrafts.write(composerKey, '')
      }
      onCreated(created.id, payload.text)
    } catch (err) {
      setError(errorCopy(err))
      setSending(null)
    }
  }

  return (
    <div className="chatview bp-start" ref={viewRef}>
      <div className="cv-body">
        <div className="cv-main">
          <div className="cv-scroll">
            {sending ? (
              <div className="cv-thread">
                <div className="cv-user pv">{sending}</div>
                <p className="cv-node cv-note" role="status">Starting {appName}…</p>
              </div>
            ) : (
              <div className="bp-hello">
                {face}
                <p>{line}</p>
                {starters.length > 0 && !disabled && !missing && (
                  <div className="bp-starters">
                    {starters.map((starter) => (
                      <button key={starter} type="button" onClick={() => send(starter)}>{starter}</button>
                    ))}
                  </div>
                )}
              </div>
            )}
          </div>
          <div className="cv-composer">
            {cards}
            {!config.backend && <BotRunNotice run={run} className="bp-trouble--composer" />}
            <div className="cv-box" onDragOver={attachInput.onDragOver} onDrop={attachInput.onDrop}>
              <AttachmentChips composerKey={composerKey} takesImages={takesImages} app={appName} />
              <div className={`cv-foot${compact ? ' is-compact-composer' : ' is-full'}${phone ? ' is-stacked' : tall ? ' is-tall' : ''}`}>
                {attachInput.button}
                <textarea ref={inputRef} aria-label="Message" rows={1} value={sending && text.trim() === sending ? '' : text}
                  placeholder={disabled ?? `Message ${name}`} disabled={Boolean(disabled)} spellCheck={false}
                  onFocus={() => setFocusedComposer(composerKey)} onPaste={attachInput.onPaste}
                  onChange={(event) => setText(event.target.value)}
                  onKeyDown={(event) => {
                    if (event.key !== 'Enter' || event.shiftKey || event.altKey || phone || event.nativeEvent.isComposing) return
                    event.preventDefault()
                    send()
                  }} />
                {!config.backend && <BotRunPickers run={run} value={config} onChange={onRun} look="composer" named={!compact} disabled={Boolean(sending)} />}
                <div className="nc-send-group">
                  <ChatSendActions runAction={null} showSend canSend={canSend} sendLabel="Send message" sendHint={blocked || 'Send'} onSend={() => send()} />
                </div>
              </div>
            </div>
            <div className="cv-under" />
            {error && <p className="cv-error-line" role="alert">{error}</p>}
          </div>
        </div>
      </div>
    </div>
  )
}
