// A conversation with nothing in it yet: the face, what to say first, and the
// composer already where it stays. The first message makes the chat, and the
// chat view takes over in the same place.

import { useEffect, useRef, useState } from 'react'
import { AttachmentChips, useAttachInput, useAttachments } from './ComposerAttachments.jsx'
import ChatSendActions from './ChatSendActions.jsx'
import { HeldMessages, ProblemNotice } from './ComposerNotices.jsx'
import { ComposerStart } from './SlashMenu.jsx'
import { setFocusedComposer } from './attachments.js'
import { BotRunNotice, BotRunPickers, useBotRun } from './BotRun.jsx'
import { START_WORDS, startMessage } from './bot-start-words.js'
import { PERMISSION_MODES, permissionModeLabel } from './bots.js'
import { outgoing, outgoingOrThrow, takesNoPictures, takesPictures } from './composer-attachments.js'
import { COMPACT_CHAT_VIEW_WIDTH } from './compact-composer.js'
import { advanceComposerDraft } from './composer-insert.js'
import { focusComposerSpace } from './composer-cursor.js'
import { HeldPictures } from './chat-images.jsx'
import { ownModelRows } from './model-display.js'
import { modelChoices, modelSections } from './models/model-sections.js'
import { moveComposer, outbox } from './outbox.js'
import { useCompactComposer, usePhoneLayout } from './phone-layout.js'
import { sendProblem } from './send-problem.js'
import { refusalFor } from './slash-actions.js'
import { BOT_PERMISSIONS, rememberPermission } from './last-permission.js'
import { useComposerMenus } from './useComposerMenus.jsx'
import { useComposerDraft, useOutbox } from './useComposerDraft.js'
import { holdTyping } from './composer-cursor.js'
import { useComposerCursor } from './useComposerCursor.js'
import { useComposerGrow } from './use-composer-grow.js'

export default function BotStart({
  composerKey, name, line, face, config, machine = null, starters, disabled = null, cards = null,
  create, follow, onCreated, onRun, focused = true,
}) {
  const phone = usePhoneLayout()
  const viewRef = useRef(null)
  const compact = useCompactComposer(viewRef, COMPACT_CHAT_VIEW_WIDTH, true) || phone
  const run = useBotRun(config, machine)
  const [text, setText] = useComposerDraft(composerKey)
  const attached = useAttachments(composerKey)
  const held = useOutbox(composerKey)
  const onItsWay = held.filter((message) => message.state === 'sending')
  const sending = onItsWay.length > 0
  const [error, setError] = useState(null)
  const openPicker = useRef(null)
  const inputRef = useRef(null)
  const tall = useComposerGrow(inputRef, text, true)
  const { appName, remote } = run
  const takesImages = takesPictures(run.app, run.appId)
  const missing = !config.backend && run.trouble?.blocks ? run.trouble.text : null
  const blocked = missing ?? outgoing(text, attached, { images: takesImages, app: appName, remote }).error
  const canSend = Boolean(text.trim() || attached.length) && !disabled && !blocked
  const attachInput = useAttachInput(composerKey, {
    enabled: takesImages, disabled: Boolean(disabled), onError: setError,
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
    enabled: Boolean(run.appId) && !disabled,
    runs: picks ? START_WORDS : [],
    choicesFor: (arg) => {
      if (arg === 'model') return modelChoices(modelItems)
      if (arg === 'effort') return run.efforts.map((id) => ({ id }))
      if (arg === 'permission') return PERMISSION_MODES.map(({ id, label }) => ({ id, name: label }))
      return []
    },
    panel: {
      model: picks && run.app?.available ? { value: run.modelName, open: open('model') } : null,
      effort: picks && run.efforts.length ? { tiers: run.efforts, value: run.effort, set: (effort) => onRun({ effort }) } : null,
      permission: picks ? { value: permissionModeLabel(permission), open: open('permission') } : null,
    },
  })

  useEffect(() => {
    if (focused && !phone && !disabled) setFocusedComposer(composerKey)
  }, [composerKey, focused, phone, disabled])
  useComposerCursor(inputRef, viewRef, { id: composerKey, focused, phone, held: Boolean(disabled) })

  // What the words are, without the ones for the pickers.
  const readMessage = (words, items, { starter = false } = {}) => {
    const said = words.trim()
    const refused = !starter && refusalFor(said, menus.commands, { app: appName, listed: menus.listed })
    if (refused) throw new Error(refused)
    const message = !starter && picks ? startMessage(said, { config, run, items: modelItems, appCommands: menus.appCommands }) : { text: said, change: null }
    return { ...message, payload: outgoingOrThrow(message.text, items, { images: takesImages, app: appName, remote }) }
  }

  const work = async ({ id, text: words, items, way }, { after: chat }) => {
    const { text: message, change, payload } = readMessage(words, items, { starter: way === 'starter' })
    // The message before it made the chat.
    if (chat) {
      await follow(chat, payload.text, [], payload.attachments, { requestId: outbox.asking(id, 'queue').requestId })
      return chat
    }
    const { requestId, first } = outbox.asking(id, 'create', [payload.text, change])
    const created = await create(payload.text, { attachments: payload.attachments, returnDelivery: true, requestId, firstRequestId: first, run: change })
    // The message goes with its chat, and so do words typed meanwhile.
    outbox.note(id, { text: message, said: payload.text, going: 'prompt' })
    holdTyping(created.id, { lines: phone })
    moveComposer(composerKey, created.id, { place: { after: null } })
    onCreated(created.id)
    await created.delivery
    return created.id
  }

  const goOut = async (sent) => {
    setError(null)
    const { why } = await sent
    if (why) setError(why)
  }

  const send = async (starter = null) => {
    if (starter == null ? !canSend : sending || disabled || missing) return
    if (starter == null) {
      let message
      try {
        message = readMessage(text, attached)
        // The chat being made has its settings: words for the pickers wait.
        if (sending && message.change) return
      } catch (err) {
        setError(sendProblem(err))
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
      advanceComposerDraft(composerKey)
    }
    const { id } = outbox.take(composerKey, starter == null ? {} : { text: starter, way: 'starter' })
    await goOut(outbox.send(id, work))
  }

  return (
    <div className="chatview bp-start" ref={viewRef}>
      <div className="cv-body">
        <div className="cv-main">
          <div className="cv-scroll">
            {sending ? (
              <div className="cv-thread">
                {onItsWay.map((message) => (
                  <div key={message.id} className="cv-user">
                    {message.text && <div className="pv" dir="auto">{message.text}</div>}
                    {message.pictures > 0 && <HeldPictures items={message.items} />}
                  </div>
                ))}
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
            <div className="cv-box" onClick={focusComposerSpace} onDragOver={attachInput.onDragOver} onDrop={attachInput.onDrop}>
              {menus.element}
              <ProblemNotice text={error} />
              <HeldMessages messages={held} canRetry={!disabled && !missing} canEdit={!text.trim() && !attached.length}
                onRetry={({ id }) => goOut(outbox.retry(composerKey, id, work))}
                onEdit={({ id }) => { if (outbox.edit(composerKey, id)) inputRef.current?.focus() }}
                onRemove={({ id }) => outbox.drop(composerKey, id)} />
              <AttachmentChips composerKey={composerKey} takesImages={takesImages} app={appName} />
              <div className={`cv-foot${compact ? ' is-compact-composer' : ' is-full'}${phone ? ' is-stacked' : tall ? ' is-tall' : ''}`}>
                <ComposerStart menus={menus} disabled={Boolean(disabled)}>{attachInput.button}</ComposerStart>
                <textarea {...menus.fieldProps} ref={inputRef} aria-label="Message" dir="auto" rows={1} value={text}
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
                {!config.backend && <BotRunPickers run={run} value={config} onChange={onRun} look="composer" named={!compact} openRef={openPicker} disabled={sending} />}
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
