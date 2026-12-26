// A conversation with nothing in it yet: the face, what to say first, and the
// composer already where it stays. The first message makes the chat, and the
// chat view takes over in the same place.

import { useEffect, useRef, useState } from 'react'
import { AttachmentChips, useAttachInput, useAttachments } from './ComposerAttachments.jsx'
import ChatSendActions from './ChatSendActions.jsx'
import { ProblemNotice } from './ComposerNotices.jsx'
import { ComposerStart } from './SlashMenu.jsx'
import { moveAttachments, removeAttachment, setFocusedComposer } from './attachments.js'
import { BotRunNotice, BotRunPickers, useBotRun } from './BotRun.jsx'
import { START_WORDS, startMessage } from './bot-start-words.js'
import { PERMISSION_MODES, permissionModeLabel } from './bots.js'
import { outgoing, outgoingOrThrow, takesNoPictures, takesPictures } from './composer-attachments.js'
import { COMPACT_CHAT_VIEW_WIDTH } from './compact-composer.js'
import { composerDrafts } from './composer-drafts.js'
import { advanceComposerDraft } from './composer-insert.js'
import { recoverDraft } from './composer-recovery.js'
import { ownModelRows } from './model-display.js'
import { modelChoices, modelSections } from './models/model-sections.js'
import { useCompactComposer, usePhoneLayout } from './phone-layout.js'
import { noteUnanswered, sendOnce } from './send-again.js'
import { canTryAgain, sendProblem } from './send-problem.js'
import { refusalFor } from './slash-actions.js'
import { BOT_PERMISSIONS, rememberPermission } from './last-permission.js'
import { useComposerMenus } from './useComposerMenus.jsx'
import { useComposerDraft } from './useComposerDraft.js'
import { useComposerCursor } from './useComposerCursor.js'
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
  // { text, again }: `again` sends the same thing once more.
  const [error, setError] = useState(null)
  const openPicker = useRef(null)
  const inputRef = useRef(null)
  const tall = useComposerGrow(inputRef, text, true)
  const { appName, remote } = run
  const takesImages = takesPictures(run.app, run.appId)
  const missing = !config.backend && run.trouble?.blocks ? run.trouble.text : null
  const blocked = missing ?? outgoing(text, attached, { images: takesImages, app: appName, remote }).error
  const canSend = Boolean(text.trim() || attached.length) && !sending && !disabled && !blocked
  const attachInput = useAttachInput(composerKey, {
    enabled: takesImages, disabled: Boolean(disabled || sending), onError: (words) => setError(words ? { text: words } : null),
    refuse: takesImages ? null : takesNoPictures(appName), inputRef, setText,
  })

  // The pickers under the message are the bot's run, so a bot that brings its
  // own program has none, and no row for them either.
  const picks = !config.backend
  const open = (kind) => () => openPicker.current?.(kind)
  const permission = config.permission_mode ?? BOT_PERMISSIONS.default_permission
  const { items: modelItems } = modelSections({
    app: run.appId, appName, appModels: ownModelRows(run.models, run.appId), connections: run.connections, sharing: run.sharing, canConnect: false,
  })
  const menus = useComposerMenus({
    text, setText, inputRef,
    harness: run.appId, deviceId: remote ? machine : null, inChat: false,
    enabled: Boolean(run.appId) && !disabled && !sending,
    runs: picks ? START_WORDS : [],
    choicesFor: (arg) => {
      if (arg === 'model') return modelChoices(modelItems)
      if (arg === 'effort') return run.efforts.map((id) => ({ id }))
      if (arg === 'permission') return PERMISSION_MODES.map(({ id, label }) => ({ id, name: label }))
      return []
    },
    panel: {
      attach: () => attachInput.pickFile(),
      model: picks && run.app?.available ? { value: run.modelName, open: open('model') } : null,
      effort: picks && run.efforts.length ? { tiers: run.efforts, value: run.effort, set: (effort) => onRun({ effort }) } : null,
      permission: picks ? { value: permissionModeLabel(permission), open: open('permission') } : null,
    },
  })

  useEffect(() => {
    if (focused && !phone && !disabled) setFocusedComposer(composerKey)
  }, [composerKey, focused, phone, disabled])
  useComposerCursor(inputRef, viewRef, { id: composerKey, focused, phone, held: Boolean(disabled) })

  const send = async (starter = null) => {
    if (starter == null ? !canSend : sending || disabled || missing) return
    const said = (starter ?? text).trim()
    let message = { text: said, change: null }
    try {
      const refused = starter == null && refusalFor(said, menus.commands, { app: appName, listed: menus.listed })
      if (refused) throw new Error(refused)
      if (starter == null && picks) message = startMessage(said, { config, run, items: modelItems, appCommands: menus.appCommands })
    } catch (err) {
      setError({ text: sendProblem(err) })
      return
    }
    if (message.change) {
      if (message.change.permission_mode) rememberPermission(BOT_PERMISSIONS.id, message.change.permission_mode, BOT_PERMISSIONS.permission_modes)
      onRun(message.change)
    }
    // Only words for the pickers: they are set, and there is nothing to send.
    if (!message.text.trim() && !attached.length) {
      setText('')
      setError(null)
      return
    }
    const clearDraft = starter == null ? captureDraft() : null
    const sent = starter == null ? [...attached] : []
    if (starter == null) advanceComposerDraft(composerKey)
    setSending(message.text || 'Picture')
    setError(null)
    try {
      const payload = outgoingOrThrow(message.text, sent, { images: takesImages, app: appName, remote })
      const created = await sendOnce(composerKey, [payload.text, payload.attachments], 'create',
        (_way, requestId) => create(payload.text, { attachments: payload.attachments, returnDelivery: true, requestId, run: message.change }))
      created.delivery?.catch((err) => {
        noteUnanswered(created.id, [payload.text.trim(), [], payload.attachments], 'prompt', err)
        recoverDraft(created.id, message.text, sent)
      })
      for (const item of sent) removeAttachment(composerKey, item.id)
      moveAttachments(composerKey, created.id)
      clearDraft?.()
      // Words typed while the App was starting go on in the chat's composer.
      if (starter == null) composerDrafts.move(composerKey, created.id)
      onCreated(created.id, payload.text)
    } catch (err) {
      setError({ text: sendProblem(err), again: canTryAgain(err) ? { starter } : null })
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
                <div className="cv-user"><div className="pv" dir="auto">{sending}</div></div>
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
              {menus.element}
              <ProblemNotice text={error?.text ?? null} canRetry={!sending && !disabled && !missing}
                onRetry={error?.again ? () => send(error.again.starter) : null} />
              <AttachmentChips composerKey={composerKey} takesImages={takesImages} app={appName} />
              <div className={`cv-foot${compact ? ' is-compact-composer' : ' is-full'}${phone ? ' is-stacked' : tall ? ' is-tall' : ''}`}>
                <ComposerStart menus={menus} disabled={Boolean(disabled || sending)}>{attachInput.button}</ComposerStart>
                <textarea {...menus.fieldProps} ref={inputRef} aria-label="Message" dir="auto" rows={1} value={sending && text.trim() === sending ? '' : text}
                  placeholder={disabled ?? `Message ${name}`} disabled={Boolean(disabled)} spellCheck={false}
                  onFocus={() => setFocusedComposer(composerKey)} onPaste={attachInput.onPaste}
                  onChange={(event) => {
                    setText(event.target.value)
                    menus.track(event)
                  }}
                  onKeyUp={menus.track} onClick={menus.track} onBlur={menus.dismiss}
                  onKeyDown={(event) => {
                    if (menus.onKeyDown(event)) return
                    if (event.key !== 'Enter' || event.shiftKey || event.altKey || phone || event.nativeEvent.isComposing) return
                    event.preventDefault()
                    send()
                  }} />
                {!config.backend && <BotRunPickers run={run} value={config} onChange={onRun} look="composer" named={!compact} openRef={openPicker} disabled={Boolean(sending)} />}
                <div className="nc-send-group">
                  <ChatSendActions runAction={null} showSend canSend={canSend} sendLabel="Send message" sendHint={blocked || 'Send'} onSend={() => send()} />
                </div>
              </div>
            </div>
            <div className="cv-under" />
          </div>
        </div>
      </div>
    </div>
  )
}
