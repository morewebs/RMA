import ComponentBoundary, { RenderPart } from './ComponentBoundary.jsx'
import { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react'
import MovedLine from './MovedLine.jsx'
import { useChatMove } from './use-move-away.js'
import MotionFold from './MotionFold.jsx'
import { dockComposer, liftPrompt, motionAllowed } from './workspace-motion.js'
import { createPortal } from 'react-dom'
import {
  ArrowUpRight,
  ArrowsLeftRight,
  ChatDots,
  CaretDown,
  CaretRight,
  PencilSimple,
  Play,
  Robot,
  SidebarSimple,
  X,
  ArrowBendUpLeft,
  ImageSquare,
  Copy,
  CursorText,
  DotsThree,
  LinkSimple,
  Trash,
  Globe,
} from '@phosphor-icons/react'
import { useConsole } from './state/console.jsx'
import { chatAccess, deviceName, signedIn } from './cloud.js'
import { railItems } from './state/reducer.js'
import { groupsAtWork, railActivity, reasoningLabel, workRail, workStep } from './quiet-rail.js'
import { elapsedLabel, groupSentence, heldLine, stepLine } from './step-words.js'
import { browserTool, isBrowserTool } from './browser-tools.js'
import { appTag, harnessLabel } from './harness-names.js'
import { findModel, modelDisplayName, ownModelRows, prettyModelName } from './model-display.js'
import { permissionChoices, permissionModeLabel, resolvePermissionWord } from './permission-modes.js'
import { HarnessMark } from './brand-marks.jsx'
import { pickable } from './harness-manager.js'
import HarnessManagerModal from './HarnessManagerModal.jsx'
import { appSwitchAvailability } from './app-selection.js'
import { useAppAccounts } from './use-app-accounts.js'
import {
  BORROWED_MODELS, CHATGPT_PLAN, accountModels, accountSupport, chatAccountName, chatAccountNotice, chatAccountState,
  appPick, pickedAccountId, savedAccountChoice,
} from './app-accounts.js'
import SignInModal from './SignInModal.jsx'
import { isCommandRun, shellInner } from './command-card.js'
import { renderMarkdown } from './markdown.js'
import { bodyPreview, MAX_RENDER_LINES, shouldRenderLive } from './render-budget.js'
import { jsonCaption, jsonIsLarge, jsonShape, readJson } from './json-card.js'
import ContextRing from './ContextRing.jsx'
import ContextSheet from './ContextSheet.jsx'
import { useAddedContext } from './added-context.js'
import { useContextUsage } from './context-usage.js'
import ChatHeader from './ChatHeader.jsx'
import ChatSendActions from './ChatSendActions.jsx'
import DecisionCard, { BrowserFacts, TeamFacts } from './DecisionCard.jsx'
import QuestionCard from './QuestionCard.jsx'
import { activeQuestions, chatQuestion, submitQuestion } from './chat-question.js'
import { chatSendActions, composerDelivery, followUpDelivery } from './chat-send.js'
import { acceptsText, answerWith } from './composer-answer.js'
import { BoxNotice, HeldMessages, ProblemNotice, QuestionNotice } from './ComposerNotices.jsx'
import LimitNotice from './LimitNotice.jsx'
import { plainWords, sendProblem } from './send-problem.js'
import { questionDrafts } from './question-drafts.js'
import { splitReferences } from './document-reference.js'
import LatestButton from './LatestButton.jsx'
import { CopyReply, Reply, copyCode } from './ReplyTools.jsx'
import { jumpStart, newestWords, stillFollows } from './latest.js'
import { typedEffort } from './effort-picker.js'
import { useComposerCursor } from './useComposerCursor.js'
import PickerMenu from './PickerMenu.jsx'
import { renderRoom, useAppRoom } from './use-app-room.jsx'
import PermissionIcon, { permissionPickerIcon } from './PermissionIcon.jsx'
import { composerOpener } from './composer-controls.js'
import { usePickerDismissal } from './use-picker-dismissal.js'
import { botPermission, chatRun } from './bot-run.js'
import { rememberPermission } from './last-permission.js'
import ModelButton from './models/ModelButton.jsx'
import ModelPicker from './models/ModelPicker.jsx'
import {
  APP_SOURCE, connectedModel, connectedModelName, connectionOf, modelChoices, modelSections,
  sourceProblem, takesConnections, typedModel,
} from './models/model-sections.js'
import AddModels from './models/AddModels.jsx'
import { actionWords, hitPlanLimit, openingModel, sourceRepair, voiceOnly } from './models/connections.js'
import { followCheck } from './models/connect-flow.js'
import { ChatGPTUsageLink } from './AppAccounts.jsx'
import { hasTauri, isMobile, webLinkTarget } from './platform.js'
import { useCompactComposer, usePhoneLayout } from './phone-layout.js'
import { KEYBOARD_EVENT } from './phone/native.js'
import { useComposerRoom } from './phone/use-composer-room.js'
import { findDevServers } from './devservers.js'
import { isBrowsing, requestBrowser } from './browser-placement.js'
import SiteButtons from './SiteButtons.jsx'
import { followsSites, opensSites } from './visit-site.js'
import { usePrivacyMode } from './privacy.js'
import { useHint, useModelSwitches, usePaletteSource, useShortcut } from './keyboard.jsx'
import { useComposerMenus } from './useComposerMenus.jsx'
import { ComposerStart } from './SlashMenu.jsx'
import { knownChats, mentionedChats, onlyCommands, ownCommands, takeCommands } from './composer-menus.js'
import { ACTION_TARGETS, canRunCommand, lastAnswer, refusalFor } from './slash-actions.js'
import { HelpModal, StatusModal } from './SlashDialogs.jsx'
import { requestApp } from './app-requests.js'
import { openPopup } from './popups.js'
import ChangesModal, { openChanges } from './ChangesModal.jsx'
import ChangesButton from './ChangesButton.jsx'
import ChatFiles from './features/files/ChatFiles.jsx'
import FilesButton from './features/files/FilesButton.jsx'
import ChatTerminal from './features/terminal/ChatTerminal.jsx'
import TerminalButton from './features/terminal/TerminalButton.jsx'
import { canCopyChat, chatMarkdown, copiedLine } from './chat-markdown.js'
import { focusAtEnd, focusComposerSpace } from './composer-cursor.js'
import { claimInserter, advanceComposerDraft } from './composer-insert.js'
import { hasArrived, outbox, placeIn } from './outbox.js'
import { shownIn, waitingMessages } from './waiting-messages.js'
import { useWaitingFor } from './use-waiting-messages.js'
import { useEarlyWake } from './early-start.js'
import { scopedComposerKey } from './composer-scope.js'
import { offeredSuggestion, suggestionKey } from './prompt-suggestion.js'
import { useIslandFiles } from './features/island/chat-files.js'
import { useComposerDraft, useOutbox, useSettled } from './useComposerDraft.js'
import FileChangeCard from './FileChangeCard.jsx'
import { fileChangeCards } from './file-change-card.js'
import { machineAsk, toolTitle } from './decision-text.js'
import { addAttachment, setFocusedComposer } from './attachments.js'
import { AttachmentChips, useAttachInput, useAttachments } from './ComposerAttachments.jsx'
import { outgoing, outgoingOrThrow, takesNoPictures, takesPictures } from './composer-attachments.js'
import { titleWriter } from './rename-chat.js'
import { ChatImages, HeldPictures, chatImageDataUrl } from './chat-images.jsx'
import { ShownCards, WorkTiles } from './chat-media.jsx'
import RichReply from './RichReply.jsx'
import { consoleError, errorCopy } from './error-copy.js'
import { isTeamTool, teamTool, workersOf } from './team.js'
import { requestBeside } from './team-placement.js'
import TeamBar from './TeamBar.jsx'
import TeamChip from './TeamChip.jsx'
import TaskStrip from './TaskStrip.jsx'
import { loadPrefs, savePrefs } from './settings.js'
import { CHANGES_VIEW_WIDTH, COMPACT_CHAT_VIEW_WIDTH, TERMINAL_VIEW_WIDTH, WORKERS_VIEW_WIDTH } from './compact-composer.js'
import { useComposerGrow } from './use-composer-grow.js'
import { haptic } from './haptics.js'
import { useChatHaptics } from './phone/use-chat-haptics.js'
import { selectWords, useMessagePress } from './phone/message-press.js'
import ContextMenu from './ContextMenu.jsx'
import { useRowGlide } from './use-row-glide.js'
import PluginComposerButtons from './PluginComposerButtons.jsx'
import { allowsIntegrations } from './integration-mode.js'
import TurnRevertModal from './TurnRevertModal.jsx'
import ApprovalCard, { ConversationAllowancesBar, afterApprovalDecision } from './ApprovalCard.jsx'
import ArtifactPanel from './ArtifactPanel.jsx'
import { createBotsClient } from './bots.js'
import { buildRewindSeed, canRewindMessage, forkBeforeMessage } from './turn-revert.js'
import { placeWords, useGitPlaces } from './git-places.js'
import { readCatalog } from './catalog-read.js'
import './chatview.css'
import './composer.css'
import './team.css'

// The harnesses that run one process per prompt cannot take a message
// mid-turn: Steer interrupts the turn and runs the message next there.
const SELECT_HINT = 'Hold a word to select it. Tap elsewhere when you are done.'
const INTERRUPT_STEER = new Set(['grok', 'agy'])

/// Who a message came from when it was another agent's word, not the
/// user's: "from <title>", opening that chat beside this one - and, on a
/// worker's first message, "Started by <lead>" (its way back to the lead).
function OriginChip({ origin, chatId, started }) {
  const { sessions } = useConsole()
  const known = (sessions ?? []).some((s) => s.id === origin.chat)
  return (
    <button
      type="button"
      className="cv-origin"
      disabled={!known}
      onClick={() => requestBeside({ from: chatId, chat: origin.chat })}
      title={
        started
          ? 'This chat was started by another chat\'s agent - open it beside this one'
          : origin.report
            ? 'A report from a worker, not from you - open its chat beside this one'
            : 'Another agent sent this, not you - open its chat beside this one'
      }
    >
      <ArrowBendUpLeft size={11} />
      <span className="pv">
        {started ? 'Started by ' : 'from '}
        {origin.title}
      </span>
    </button>
  )
}

/// The teammate who wrote a message, or answered, in a chat handed to them.
function SaidBy({ by, className = 'cv-by' }) {
  const { cloud } = useConsole()
  if (!by) return null
  return by === cloud?.account?.email ? <span className={className}>You</span> : <span className={`${className} pv`}>{by}</span>
}

/// The choice the harness's own words gave the answered decision - the
/// option's label, never its wire id.
const decisionAnswer = (item) =>
  item.options.find((option) => option.id === item.answeredChoice)?.label ?? item.answeredChoice ?? ''

/// One markdown body, priced: a settled body's text never changes again,
/// so it parses once and the cache stands through every later rail render
/// - a stream delta used to re-parse every earlier message. A live body
/// (a token stream) re-parses at most once every 100ms; between beats the
/// last HTML stands, and React sees the same string and skips the
/// innerHTML write, so a fast token beat neither re-parses nor rewrites
/// the growing reply per token. The cache keys on the text, not the item
/// object: the reducer folds deltas into the live item in place, so item
/// identity would freeze while the text grew - a changed text re-parses,
/// an unchanged one reuses the cached HTML.
// The browser opens beside a chat in the desktop app only: a phone has no
// browser pane, and a plain browser tab has no browser to show.
const BESIDE = hasTauri && !isMobile

// Dev server addresses per text, kept while the text is the same: the
// timeline re-renders on every streamed token, and a long reply must not be
// searched again each time.
const devCache = new Map()
function devServersIn(text) {
  if (!text) return []
  let found = devCache.get(text)
  if (!found) {
    if (devCache.size > 400) devCache.clear()
    found = findDevServers(text)
    devCache.set(text, found)
  }
  return found
}

function MarkdownBody({ text, live = false, className, tail = '', messageId, copy = true, pictures = false }) {
  const cache = useRef({ text: null, live: false, html: '', at: 0 })
  let html = cache.current.html
  if ((cache.current.text !== text || cache.current.live !== live) &&
      (!live || shouldRenderLive(cache.current.at))) {
    html = renderMarkdown(text, { live, copy, pictures: live && pictures })
    cache.current = { text, live, html, at: Date.now() }
  }
  return <p className={className} data-search-message={messageId} tabIndex={messageId ? -1 : undefined} onClick={copy ? copyCode : undefined}
    dangerouslySetInnerHTML={{ __html: html + tail }} />
}

const RING = [[16, 4], [24.5, 7.5], [28, 16], [24.5, 24.5], [16, 28], [7.5, 24.5], [4, 16], [7.5, 7.5]]

/// The agent is working: a ring of dots that light up in turn.
function WorkingRing({ live = true }) {
  return (
    <svg className="cv-ring" data-record={live ? undefined : ''} viewBox="0 0 32 32" aria-hidden="true">
      {RING.map(([cx, cy], i) => <circle key={`${cx}-${cy}`} cx={cx} cy={cy} r="2"
        style={{ '--phase': `${(i - RING.length) * 0.1875}s` }} />)}
      <path d="M7 8H25M7 16H25M7 24H19" fill="none" stroke="currentColor" strokeWidth="3" strokeLinecap="round" />
    </svg>
  )
}

function ChatWait({ label }) {
  return (
    <p className="cv-node cv-activity-note" role="status">
      <WorkingRing />
      {label}
    </p>
  )
}

/// Nearly every reply ends its turn within a moment. A line that came and went
/// each time would be noise, so it waits until the reply clearly did not.
function LaterWait({ label }) {
  const [shown, setShown] = useState(false)
  useEffect(() => {
    const wait = setTimeout(() => setShown(true), 3000)
    return () => clearTimeout(wait)
  }, [])
  return shown ? <ChatWait label={label} /> : null
}

function TraceToggle({ icon: Icon, open, onToggle, controls, children }) {
  const Caret = open ? CaretDown : CaretRight
  return (
    <button type="button" className="cv-trace-toggle" aria-expanded={open} aria-controls={open ? controls : undefined}
      onClick={onToggle}>
      <Icon className="cv-trace-icon" size={15} aria-hidden="true" />
      <span className="cv-trace-label">{children}</span>
      <Caret className="cv-trace-caret" size={11} aria-hidden="true" />
    </button>
  )
}

// The current step always owns layout and the accessible name. Only one
// outgoing line can exist, even when several results arrive in one frame.
function SwapText({ text }) {
  const [line, setLine] = useState({ text })
  const outgoing = useRef(null)
  if (line.text !== text) setLine({ text, previous: line.text })
  useLayoutEffect(() => {
    if (!line.previous) return
    const [exit] = outgoing.current.getAnimations?.() ?? []
    const clear = () => setLine(current => current === line ? { text: line.text } : current)
    if (exit) exit.finished.then(clear, clear)
    else clear()
  }, [line])
  return (
    <span className="cv-swap">
      {line.previous && <span ref={outgoing} key={`old-${line.previous}`} className="cv-swap-old" aria-hidden="true">{line.previous}</span>}
      <span key={`current-${text}`} className="cv-swap-text">{text}</span>
    </span>
  )
}

/// The live line's timer, counted from when the group's first step began.
function Elapsed({ since }) {
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    const tick = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(tick)
  }, [])
  return <span className="cv-work-time">{elapsedLabel(now - since)}</span>
}

/// What a live group says right now: the step that is running, in the
/// agent's own words where it gave them, or Thinking between steps.
function liveWords(items, { sessions, chatId }) {
  const running = items.findLast((item) => item.kind === 'tool' && item.result == null)
  if (!running || items.at(-1)?.kind === 'reasoning-stream') return 'Thinking'
  if (isTeamTool(running.name)) return teamTool(running.name, running.input, { ask: true, sessions, chatId }).label
  return stepLine(running, true)
}

/// Between two quick steps the live line keeps the step it showed, so it
/// does not flicker to Thinking for half a second each time. Only a pause
/// longer than a beat reads as thinking.
function useSteadyWords(words, live) {
  const [held, setHeld] = useState(words)
  useEffect(() => {
    if (!live || words !== 'Thinking' || held === 'Thinking') {
      setHeld(words)
      return undefined
    }
    const wait = setTimeout(() => setHeld(words), 1200)
    return () => clearTimeout(wait)
  }, [words, live]) // eslint-disable-line react-hooks/exhaustive-deps
  return live ? held : words
}

/// A run of the agent's work: one line that says what it did (or, while it
/// runs, what it is doing and for how long), opening to one row per step.
// Work row for a turn. Named at module scope so the rail can render it.
function WorkCluster({ items, active, atWork, chat }) {
  const { sessions } = useConsole()
  const [open, setOpen] = useState(false)
  const id = useId()
  const mounted = useRef(Date.now())
  const tools = items.filter((item) => item.kind === 'tool')
  const words = useSteadyWords(active ? liveWords(items, { sessions, chatId: chat.id }) : groupSentence(tools, atWork), active)
  const since = items.find((item) => Number.isFinite(item.startedAt))?.startedAt ?? mounted.current
  return (
    <div className={`cv-node cv-work${active ? ' is-live' : ''}`}>
      <button type="button" className="cv-work-head" aria-expanded={open} aria-controls={open ? id : undefined}
        onClick={() => setOpen(!open)}>
        <WorkingRing live={active} />
        <SwapText text={words} />
        {active && <Elapsed since={Math.min(since, Date.now())} />}
        <CaretRight className="cv-work-caret" size={12} aria-hidden="true" />
      </button>
      <MotionFold open={open}>
        {open && <ol className="cv-steps" id={id}>
          {items.map((item) => <WorkStepRow key={item.id} item={item} live={active || atWork} chat={chat} />)}
        </ol>}
      </MotionFold>
      <WorkTiles items={items} chat={chat} />
    </div>
  )
}

/// One step in an opened group: a line in words, and on a click what it
/// ran and what came back. A browser or team step reads in words; its MCP
/// name stays on hover. Never a JSON dump of its input.
function WorkStepRow({ item, live, chat }) {
  const { sessions } = useConsole()
  const [open, setOpen] = useState(false)
  const id = useId()
  if (item.kind !== 'tool') {
    const thinking = item.kind === 'reasoning-stream' && live
    return (
      <li className="cv-step">
        <button type="button" className="cv-step-line" aria-expanded={open} aria-controls={open ? id : undefined}
          onClick={() => setOpen(!open)} disabled={!item.text}>
          <span className="cv-step-words">{reasoningLabel({ live: thinking, durationMs: item.durationMs })}</span>
          {item.text && (open ? <CaretDown size={13} aria-hidden="true" /> : <CaretRight size={13} aria-hidden="true" />)}
        </button>
        <MotionFold open={open}><div id={id} className="cv-step-body"><MarkdownBody text={item.text} live={thinking} copy={false} className="cv-reasoning-body pv" /></div></MotionFold>
      </li>
    )
  }
  const step = workStep(item)
  // A call that waits for the person's decision, or that the decision
  // refused, has not run: it is named for what it would do.
  const held = item.approval === 'waiting' || item.approval === 'denied'
  // A team tool reads as "Started a Codex worker" with its brief.
  const team = isTeamTool(item.name)
    ? teamTool(item.name, item.input, { ask: held, sessions, chatId: chat.id, result: item.result })
    : null
  const running = item.result == null && live
  const words = team ? team.label : held ? heldLine(item) : stepLine(item, running)
  const files = fileChangeCards(item)
  const command = isCommandRun(item.input) ? item.input.command : null
  const state = item.approval === 'waiting' ? 'Waiting for your decision'
    : item.approval === 'denied' ? 'Denied'
      : item.state === 'failed' ? 'Failed' : item.result == null ? (live ? 'Running' : 'Stopped') : null
  const Caret = open ? CaretDown : CaretRight
  return (
    <li className="cv-step">
      <button type="button" className="cv-step-line" aria-expanded={open} aria-controls={open ? id : undefined}
        onClick={() => setOpen(!open)} title={step.browser || team ? item.name : undefined}>
        <span className="cv-step-words pv">{words}</span>
        {state && <span className={`cv-step-state${state === 'Failed' ? ' is-failed' : ''}`}>{state}</span>}
        <Caret size={11} aria-hidden="true" />
      </button>
      <MotionFold open={open}>{open && (
        <div className="cv-step-body cv-work-body" id={id}>
          {command && <pre className="cv-step-cmd pv"><span aria-hidden="true">$ </span>{shellInner(command)}</pre>}
          {!command && step.hint && !team && !step.browser && <code className="cv-step-hint pv">{step.hint}</code>}
          {step.browser && <BrowserFacts facts={step.browser} />}
          {team && <TeamFacts facts={team} />}
          {files.length > 0 && (
            <section className="cv-file-list" aria-label="File changes">
              {files.map((file, i) => <FileChangeCard key={`${item.id}-${i}`} file={file} result={item.result} />)}
            </section>
          )}
          {step.out && !files.length && <StepOut step={step} />}
          {/* What the tool answered with besides words - an agent's
              screenshot of a page - large on a click. */}
          <ChatImages images={item.images} chat={chat} label="Screenshot" />
        </div>
      )}</MotionFold>
    </li>
  )
}

function ReasoningBlock({ item, live, tokens }) {
  const [open, setOpen] = useState(false)
  const id = useId()
  const label = reasoningLabel({ live, tokens, durationMs: item.durationMs })
  return (
    <div className="cv-node cv-reasoning">
      <TraceToggle icon={ChatDots} open={open} onToggle={() => setOpen(!open)} controls={id}>
        {label}
      </TraceToggle>
      <MotionFold open={open}>
        <div id={id}><MarkdownBody text={item.text} live={live} copy={false} className={`cv-reasoning-body pv${live ? ' live' : ''}`} /></div>
      </MotionFold>
    </div>
  )
}

/// One step's Out in an opened work row. A command's output that a Windows
/// shell printed through the wrong code page is repaired for reading; the
/// text as received stays one click away.
function StepOut({ step }) {
  const [received, setReceived] = useState(false)
  return (
    <div className="cv-io pv">
      <OutRow raw={received && step.received != null ? step.received : step.out} fold={step.fold} />
      {step.repaired && (
        <button type="button" className="cv-fold cv-fold--under" onClick={() => setReceived(!received)} aria-pressed={received}>
          {received ? 'Show repaired text' : 'Garbled characters repaired. Show as received'}
        </button>
      )}
    </div>
  )
}

/// In or Out on a tool card. JSON is fields (a url, an id, a count), not
/// a `{ "key": "..." }` dump. A long string stays a size mark. Prose that
/// is short stays readable.
function ToolIo({ label, raw }) {
  const parsed = readJson(raw)
  if (parsed) return <JsonPane label={label} value={parsed} />
  return <TextIo label={label} raw={typeof raw === 'string' ? raw : JSON.stringify(raw)} />
}

/// A tool's Out row. Every tool's output reads through ToolIo (fields, or
/// text that folds behind its size); a page read as text (the browser's
/// snapshot) runs long, so it folds whole until asked for.
function OutRow({ raw, fold }) {
  const [open, setOpen] = useState(!fold)
  if (!open) {
    return (
      <div className="cv-io-row">
        <span className="cv-io-label">Out</span>
        <button type="button" className="cv-fold" onClick={() => setOpen(true)} aria-expanded={false}>
          <CaretRight size={13} aria-hidden="true" />
          Show the page text
        </button>
      </div>
    )
  }
  return (
    <>
      <ToolIo label="Out" raw={raw} />
      {fold && (
        <button type="button" className="cv-fold cv-fold--under" onClick={() => setOpen(false)} aria-expanded>
          <CaretDown size={13} aria-hidden="true" />
          Fold the page text
        </button>
      )}
    </>
  )
}

function JsonPane({ label, value }) {
  const [open, setOpen] = useState(false)
  if (!jsonIsLarge(value)) {
    return (
      <div className="cv-io-row">
        <span className="cv-io-label">{label}</span>
        <JsonView value={value} />
      </div>
    )
  }
  const preview = bodyPreview(typeof value === 'string' ? value : JSON.stringify(value))
  return (
    <>
      <div className="cv-io-row">
        <span className="cv-io-label">{label}</span>
        <button type="button" className="cv-io-fold" onClick={() => setOpen(!open)} aria-expanded={open}>
          <span className="cv-io-meter" style={{ '--fill': preview.fill }} aria-hidden="true" />
          <span>{open ? 'Hide' : jsonCaption(value)}</span>
        </button>
      </div>
      {open && (
        <div className="cv-io-open">
          <JsonView value={value} />
        </div>
      )}
    </>
  )
}

function JsonView({ value }) {
  return <ShapeView shape={jsonShape(value)} />
}

function ShapeView({ shape, mono = false }) {
  if (!shape) return null
  if (shape.kind === 'object') {
    return (
      <div className="cv-json">
        {shape.fields.map((field) => (
          <div className="cv-json-row" key={field.key}>
            <span className="cv-json-key">{field.key}</span>
            <ShapeView shape={field.shape} mono={field.mono} />
          </div>
        ))}
        {shape.more > 0 && <div className="cv-io-more">{shape.more} more fields</div>}
      </div>
    )
  }
  if (shape.kind === 'list') {
    const noun = shape.count === 1 ? '1 item' : `${shape.count} items`
    return (
      <div className="cv-json">
        <span className="cv-json-count">{noun}</span>
        {shape.items.map((item, index) => (
          <ShapeView key={index} shape={item} />
        ))}
        {shape.more > 0 && <div className="cv-io-more">{shape.more} more items</div>}
      </div>
    )
  }
  if (shape.kind === 'url') {
    return <a className="cv-json-val cv-json-val--mono pv" href={shape.href} title={shape.href} target={webLinkTarget} rel="noopener noreferrer">{shape.label}</a>
  }
  if (shape.kind === 'folded') {
    return <FoldedText shape={shape} />
  }
  return <span className={`cv-json-val pv${mono ? ' cv-json-val--mono' : ''}`}>{shape.text}</span>
}

function FoldedText({ shape }) {
  const [open, setOpen] = useState(false)
  return (
    <span className="cv-json-fold">
      <button type="button" className="cv-io-fold" onClick={() => setOpen(!open)} aria-expanded={open}>
        <span className="cv-io-meter" style={{ '--fill': shape.fill }} aria-hidden="true" />
        <span>{open ? 'Hide' : shape.size}</span>
      </button>
      {open && <code className="pv">{shape.text}</code>}
    </span>
  )
}

function TextIo({ label, raw }) {
  const preview = bodyPreview(raw)
  const [open, setOpen] = useState(false)
  if (!preview.large) {
    return (
      <div className="cv-io-row">
        <span className="cv-io-label">{label}</span>
        <code className="pv">{preview.text}</code>
      </div>
    )
  }
  return (
    <>
      <div className="cv-io-row">
        <span className="cv-io-label">{label}</span>
        <button type="button" className="cv-io-fold" onClick={() => setOpen(!open)} aria-expanded={open}>
          <span className="cv-io-meter" style={{ '--fill': preview.fill }} aria-hidden="true" />
          <span>{open ? 'Hide' : preview.size}</span>
        </button>
      </div>
      {open && (
        <div className="cv-io-open">
          <code className="pv">{preview.text}</code>
          {preview.hidden > 0 && (
            <div className="cv-io-more">Showing the first {MAX_RENDER_LINES} lines.</div>
          )}
        </div>
      )}
    </>
  )
}

const NO_CATALOG = { models: [], borrowed: false }

// Claude, Codex, Pi, and OpenCode apply a model on the running thread
// (claude's own /model, codex thread/settings, pi's wire, OpenCode's
// session model route). Fast stays start-time on claude (its /fast is a
// toggle with no explicit-off form). Grok and Antigravity take a model
// when the process starts; an idle chat still changes it, and the daemon
// restarts that process onto the new model. A pick made
// while a turn is still working waits for its end.
const LIVE_SETTINGS = {
  claude: { model: true, effort: true, fast: false },
  codex: { model: true, effort: true, fast: true },
  pi: { model: true, effort: true, fast: false },
  opencode: { model: true, effort: true, fast: false },
}

export default function ChatView({
  chat, onBack, focused = true, web = false, paired = false, composerScope = null,
  onRename = null, onRetitle = null, searchMessage = null, onSearchMessageRevealed,
  onPopOut = null, popoutHeader = false, onAccountName = null,
  popoutActionsRef = null, toolsSlot = null, bot = null,
}) {
  // Inside Bots (`bot`), the place around this view has the name, the menu and
  // the panel: only the conversation and its composer are drawn here.
  const privacy = usePrivacyMode()
  const phone = usePhoneLayout()
  const viewRef = useRef(null)
  useComposerRoom(viewRef, phone)
  const narrowComposer = useCompactComposer(viewRef, COMPACT_CHAT_VIEW_WIDTH, true)
  const compactControls = phone || narrowComposer
  const {
    capabilities,
    capabilitiesFor,
    lastCapabilities,
    connection,
    sendPrompt,
    updateChatSettings,
    switchChatApp,
    setNextApp,
    answerDecision,
    stopChat,
    interruptChat,
    resumeChat,
    wakeChat,
    refreshChat,
    modelsFor,
    connectionsFor,
    refreshConnections,
    connectionsState,
    setChatEndpoint,
    devices,
    thisDevice,
    cloud,
    setDeviceKind,
    syncChat,
    queueMessage,
    removeQueued,
    steerQueued,
    steerMessage,
    resumeQueue,
    goOnAfterLimit,
    renameChat,
    regenerateTitle,
    chats,
    sessions,
    archived,
    setChatArchived,
    apiFor,
  } = useConsole()
  const [headerError, setHeaderError] = useState(null)
  const [refreshing, setRefreshing] = useState(false)
  const refreshInFlight = useRef(false)
  // /help and /status open the console's own dialogs; /copy and /export say
  // what they did on the line under the composer.
  const [slashDialog, setSlashDialog] = useState(null)
  const [slashNote, setSlashNote] = useState(null)
  const [pressed, setPressed] = useState(null)
  const endSelecting = useRef(null)
  useEffect(() => () => endSelecting.current?.(), [])
  const [queuedMenu, setQueuedMenu] = useState(null)
  // A synced chat may run on another device: what can be done from here.
  const access = chatAccess(chat, devices, thisDevice, cloud)
  const reachable = (access === 'here' || access === 'remote') && !bot?.deleted && !chat.over
  const canRefresh = reachable && connection.state === 'connected'
  // A teammate's chat, on their computer. One that is handed to this person is
  // written in here; its App, model and folder stay its owner's to change.
  const shared = Boolean(chat.shared)
  const elsewhere = chat.executor && chat.executor !== thisDevice
  const where = elsewhere ? deviceName(devices, chat.executor) : 'this computer'
  // A localhost address in a chat is of the machine the chat runs on. A
  // teammate's machine opens nothing here.
  const siteOf = elsewhere && !shared && !paired ? { machine: chat.executor, name: where } : null
  const hasSites = siteOf ? opensSites() : BESIDE && !elsewhere && !shared
  // The chat folder's git branch and worktree label, read from whichever
  // computer executes this chat.
  const placeApi = !paired && reachable && chat.workspace ? apiFor(elsewhere ? chat.executor : null) : null
  const placeOf = useGitPlaces(placeApi, placeApi ? [chat.workspace] : [])
  const gitPlace = placeApi ? placeWords(placeOf(chat.workspace)) : null
  const blockedDevice = privacy ? 'The other device' : where
  // Words for a machine that is away wait for it (waiting-messages.js). A bot's
  // chat and a teammate's have their own way of sending.
  const away = access === 'offline' || access === 'cut-off'
  // One that moves, or moved, takes nothing here.
  const move = useChatMove(chat.id)
  const leaves = Boolean(chat.movedTo ?? chat.movingTo) || (move != null && !['done', 'failed'].includes(move.step))
  const canHold = away && Boolean(cloud?.account?.id) && !bot && !shared && !paired && !chat.over && !leaves && (!['stopped', 'failed'].includes(chat.status) || Boolean(chat.resumable))
  // What can be done comes first: a long name is cut at the end of the field.
  const isAway = (name) => (canHold ? `Write for later. ${name} is offline.` : `Read-only while ${name} is offline.`)
  const blocked = {
    offline: isAway(blockedDevice),
    'cut-off': isAway('this device'),
    unknown: 'Connecting to your Cloud',
    'not-machine': `${blockedDevice} can't run chats for your other devices yet - turn that on to continue here`,
    'signed-out': 'Sign in to Cloud to continue this chat',
    gone: `${blockedDevice} left your Cloud - this copy is read-only`,
  }[access]
  const composerKey = scopedComposerKey(chat.id, composerScope)
  const [text, setText] = useComposerDraft(composerKey)
  // Sent and not settled: what is written next is another message.
  const held = useOutbox(composerKey)
  const waiting = useWaitingFor(chat.id, cloud?.account?.id ?? null)
  const sending = held.some((message) => message.state === 'sending')
  const [working, setBusy] = useState(false)
  const busy = working || sending
  const [savingPermission, setSavingPermission] = useState(false)
  const [error, setError] = useState(null)
  const [runError, setRunError] = useState(null)
  const [picker, setPicker] = useState(null)
  const { exiting, cancelExit, dismiss } = usePickerDismissal(setPicker)
  const pickerLeaving = exiting != null
  // `borrowed`: the list is the existing sign-in's, not the chat's account's.
  const [{ models, borrowed: borrowedModels }, setCatalog] = useState(NO_CATALOG)
  const [nextCatalog, setNextCatalog] = useState(NO_CATALOG)
  // The Models window: null, or { known, at }: the connections there were when
  // it opened, and the one to open it on (none goes straight to connecting).
  const [connecting, setConnecting] = useState(null)
  const [retrying, setRetrying] = useState(false)
  // The Apps window: an App's id opens it there, true opens the list.
  const [managingHarnesses, setManagingHarnesses] = useState(null)
  const [revertModal, setRevertModal] = useState(null)
  const [canvasOpen, setCanvasOpen] = useState(false)
  // The artifact whose card opened the canvas; none opens it on the latest.
  const [canvasArtifact, setCanvasArtifact] = useState(null)
  // The workers island is simply there, beside the conversation, while the
  // view has room for both. The header's button stands in for it only when it
  // was closed or there is no room; without room it opens over the chat.
  const noTeamRoom = useCompactComposer(viewRef, WORKERS_VIEW_WIDTH)
  const [teamWanted, setTeamWanted] = useState(() => loadPrefs().show_workers)
  const [teamOver, setTeamOver] = useState(false)
  // The changes stand beside the chat where both have room to be read, and
  // over it elsewhere. They take the canvas's and the workers' place.
  const [changesOpen, setChangesOpen] = useState(false)
  const noChangesRoom = useCompactComposer(viewRef, CHANGES_VIEW_WIDTH)
  const changesDock = !phone && !noChangesRoom && !canvasOpen
  // The chat's files and its terminal take the same place, one at a time.
  const [filesOpen, setFilesOpen] = useState(false)
  const [terminalOpen, setTerminalOpen] = useState(false)
  const narrowTerminal = useCompactComposer(viewRef, TERMINAL_VIEW_WIDTH)
  const showChanges = useCallback((next) => { setChangesOpen(next); if (next) { setFilesOpen(false); setTerminalOpen(false) } }, [])
  const showFiles = useCallback((next) => { setFilesOpen(next); if (next) { setChangesOpen(false); setTerminalOpen(false); setCanvasOpen(false) } }, [])
  const showTerminal = useCallback((next) => { setTerminalOpen(next); if (next) { setChangesOpen(false); setFilesOpen(false); setCanvasOpen(false) } }, [])
  useEffect(() => {
    if (canvasOpen) { setChangesOpen(false); setFilesOpen(false); setTerminalOpen(false) }
    else setCanvasArtifact(null)
  }, [canvasOpen])
  const teamDocks = !phone && !noTeamRoom && !canvasOpen && !(changesDock && (changesOpen || filesOpen || terminalOpen))
  const teamShown = teamDocks ? teamWanted : teamOver
  const showTeam = (next) => {
    if (!teamDocks) return setTeamOver(next)
    savePrefs({ show_workers: next })
    setTeamWanted(next)
  }
  const teamBeside = teamDocks && teamWanted && workersOf(sessions, chat.id).length > 0
  const teamChipRef = useRef(null)
  const teamChip = phone || (teamDocks && teamWanted) ? null : (
    <TeamChip buttonRef={teamChipRef} sessions={sessions} chatId={chat.id} open={teamShown} onToggle={() => showTeam(!teamShown)} />
  )
  const [rewindingId, setRewindingId] = useState(null)

  // Bot surface state: Artifact canvas toggle, Move to Bot, live semantic
  // approvals, conversation allowances, and Carry on resume trigger.
  const chatExecutor = elsewhere ? chat.executor : null
  const chatApi = useMemo(
    () => (!paired && reachable ? apiFor(chatExecutor) : null),
    [paired, reachable, apiFor, chatExecutor],
  )
  const sessionRecord = (sessions ?? []).find((s) => s.id === chat.id) ?? null
  const initialBotId = chat.botId ?? chat.bot_id ?? sessionRecord?.bot_id ?? null
  const [activeBotId, setActiveBotId] = useState(initialBotId)
  useEffect(() => {
    setActiveBotId(initialBotId)
  }, [chat.id, initialBotId])
  const [botsList, setBotsList] = useState([])
  const [botBarNote, setBotBarNote] = useState(null)
  const [movingBot, setMovingBot] = useState(false)
  const [sessionApprovals, setSessionApprovals] = useState([])
  const [conversationGrants, setConversationGrants] = useState([])
  const [carryOnReady, setCarryOnReady] = useState(false)
  const [carryOnBusy, setCarryOnBusy] = useState(false)

  useEffect(() => {
    if (paired || !chatApi?.ready) return undefined
    let cancelled = false
    const botsClient = createBotsClient({ api: chatApi })
    botsClient
      .list()
      .then((res) => {
        if (!cancelled) setBotsList(res?.workspace?.bots ?? [])
      })
      .catch(() => {})
    return () => {
      cancelled = true
    }
  }, [paired, chatApi, chat.id])

  const loadSessionGovernance = async () => {
    if (paired || !chatApi?.ready || typeof chatApi.call !== 'function') return
    try {
      const [appRes, grantRes] = await Promise.allSettled([
        chatApi.call('GET', '/approvals'),
        chatApi.call('GET', `/conversation-grants?session_id=${encodeURIComponent(chat.id)}`),
      ])
      if (appRes.status === 'fulfilled') {
        const list = Array.isArray(appRes.value?.approvals) ? appRes.value.approvals : []
        setSessionApprovals(
          list.filter((a) => a && a.session_id === chat.id && (!a.status || a.status === 'pending')),
        )
      }
      if (grantRes.status === 'fulfilled') {
        const grants = Array.isArray(grantRes.value?.grants) ? grantRes.value.grants : []
        setConversationGrants(grants)
      }
    } catch {
      /* daemon without extended governance routes keeps chat unaffected */
    }
  }

  useEffect(() => {
    setSessionApprovals([])
    setConversationGrants([])
    setCarryOnReady(false)
    setBotBarNote(null)
    if (paired || !chatApi?.ready || !activeBotId) return
    void loadSessionGovernance()
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [paired, chatApi, chat.id, activeBotId])

  const activeBotBundle = botsList.find((b) => b.config.id === activeBotId) ?? null
  const activeBotLabel = activeBotBundle
    ? `${activeBotBundle.config.name} (@${activeBotBundle.config.handle})`
    : activeBotId

  const handleMoveToBot = async (nextBotId) => {
    setPicker(null)
    if (!nextBotId || nextBotId === activeBotId) return
    if (turnOpen || chat.running) {
      setBotBarNote('Wait for the current reply to finish before moving this chat to another Bot.')
      return
    }
    if (!chatApi?.ready || typeof chatApi.call !== 'function' || movingBot) return
    setMovingBot(true)
    setBotBarNote(null)
    try {
      const res = await chatApi.call('PATCH', `/sessions/${encodeURIComponent(chat.id)}/bot`, {
        bot_id: nextBotId,
      })
      const targetBot = botsList.find((b) => b.config.id === nextBotId)
      const migratedCount = Array.isArray(res?.migrated_routines)
        ? res.migrated_routines.length
        : Number(res?.migrated_routine_count ?? 0)
      setActiveBotId(nextBotId)
      const label = targetBot ? `@${targetBot.config.handle}` : nextBotId
      setBotBarNote(
        migratedCount > 0
          ? `Moved chat to ${label} (${migratedCount} ${migratedCount === 1 ? 'routine' : 'routines'} migrated).`
          : `Moved chat to ${label}.`,
      )
    } catch (err) {
      setBotBarNote(errorCopy(err))
    } finally {
      setMovingBot(false)
    }
  }

  const handleCarryOn = async () => {
    if (!chatApi?.ready || typeof chatApi.call !== 'function' || carryOnBusy) return
    setCarryOnBusy(true)
    setBotBarNote(null)
    try {
      await chatApi.call('POST', `/sessions/${encodeURIComponent(chat.id)}/carry-on`, {})
      setCarryOnReady(false)
      setBotBarNote('Resumed Bot turn.')
    } catch (err) {
      setBotBarNote(errorCopy(err))
    } finally {
      setCarryOnBusy(false)
    }
  }

  const handleSemanticApprovalDecided = (resolved, decisionId) => {
    const { carryOn, note } = afterApprovalDecision(resolved, decisionId)
    setBotBarNote(note)
    setSessionApprovals((current) => {
      const remaining = current.filter((a) => a.id !== resolved?.id)
      if (remaining.length === 0 && carryOn) setCarryOnReady(true)
      return remaining
    })
    void loadSessionGovernance()
  }
  // A sent or queued message's pictures, as the attachments they were.
  const picturesOf = (message) => Promise.all((message.images ?? []).map(async (image) => ({
    kind: 'image', name: 'Picture', mime: image.mime,
    dataUrl: await chatImageDataUrl(apiFor(elsewhere ? chat.executor : null), image, elsewhere ? chat.id : null),
  })))
  const editInNewChat = async (item) => {
    if (rewindingId || paired) return
    const check = canRewindMessage(chat, item, { thisDevice, allowRemote: !paired && reachable })
    if (!check.allowed) {
      setHeaderError(check.reason)
      return
    }
    setRewindingId(item.id)
    setHeaderError(null)
    try {
      const api = apiFor(elsewhere ? chat.executor : null)
      // Its files and pictures go along. They are read first, so a picture
      // that cannot be read leaves no half-made chat behind.
      const { text: words, documents } = splitReferences(item.text ?? '')
      const pictures = await picturesOf(item)
      const forkResult = await forkBeforeMessage(
        api,
        chat.id,
        item.id,
        { exclusive: true },
      )
      const seed = buildRewindSeed({ forkResult, originalPrompt: words })
      if (seed.chatId) {
        requestApp('open-chat', {
          chatId: seed.chatId,
          // It runs where this chat runs, whether or not the answer says so.
          session: elsewhere && !seed.session.executor ? { ...seed.session, executor: chat.executor } : seed.session,
          draft: seed.draft,
          attachments: [...documents, ...pictures],
        })
      }
    } catch (rewindErr) {
      setHeaderError(plainWords(errorCopy(rewindErr)))
    } finally {
      setRewindingId(null)
    }
  }
  const accountState = useAppAccounts(
    apiFor,
    elsewhere ? chat.executor : null,
    !paired && reachable && chat.appAccountId ? chat.harness : null,
    // A stopped chat may have lost its account.
    { signInRevision: chat.lastError ?? '', keepListWhileRefreshing: true },
  )
  const boundAccount = accountState.accounts.find((account) => account.id === chat.appAccountId)
  const planAccount = boundAccount?.auth_kind === CHATGPT_PLAN
  const waitingForBoundAccount = Boolean(chat.appAccountId && !boundAccount)
  const [remoteCatalog, setRemoteCatalog] = useState(null)
  const [appError, setAppError] = useState(null)
  const [reconnecting, setReconnecting] = useState(null)
  const [appAttempt, setAppAttempt] = useState(0)
  const [customDraft, setCustomDraft] = useState('')
  const scrollRef = useRef(null)
  const composerBoxRef = useRef(null)
  const inputRef = useRef(null)
  const tallMessage = useComposerGrow(inputRef, text, compactControls)
  const threadRef = useRef(null)
  const followLatest = useRef(true)
  const scrolledTo = useRef(0)
  // Where a jump to the latest is going, while it is on its way.
  const jumpingTo = useRef(null)
  const rail = railItems(chat)
  const quiet = workRail(rail)
  const activity = railActivity(quiet, chat.status, { reachable })
  const atWork = groupsAtWork(quiet, chat.status, { reachable })
  // A worker's first message is the brief its lead gave it.
  const firstPrompt = rail.find((item) => item.kind === 'message' && item.role === 'user')
  const lastPrompt = chat.timeline?.findLast((item) => item.kind === 'message' && item.role === 'user')?.id ?? null
  const firstBrief = chat.parent ? firstPrompt?.id ?? null : null
  const pendingDecision = rail.find((item) => item.kind === 'decision' && item.pending)
  const questions = activeQuestions(rail)
  const blockingQuestion = questions.find(({ model }) => model.blocking)
  const openQuestion = blockingQuestion ?? questions[0] ?? null
  const pendingQuestion = openQuestion?.item
  // Which of its questions the card shows decides whether it takes text.
  const questionStep = useSyncExternalStore(questionDrafts.subscribe,
    () => (pendingQuestion ? questionDrafts.read(pendingQuestion.id)?.step ?? 0 : 0))
  const delivery = composerDelivery(chat.status, openQuestion && {
    blocking: openQuestion.model.blocking,
    takesText: acceptsText(openQuestion.model, { step: questionStep }),
  })
  // Every tool call riding the rail, keyed the way the duplicate checks
  // pair a decision with its run: (name, input). A settled approval
  // whose run is here hides - the run's step in the work row is the one
  // full record.
  const toolCalls = new Set(
    rail.filter((item) => item.kind === 'tool').map((item) => `${item.name}|${JSON.stringify(item.input)}`),
  )
  // The daemon takes a prompt on any session whose driver is alive, and
  // sending into a stopped/failed resumable chat resumes it transparently so
  // the composer never locks behind a separate Resume button.
  const alive = !['stopped', 'failed'].includes(chat.status)
  const canCompose = !leaves && (alive || Boolean(chat.resumable))
  // A chat that was never sent a message has none to load.
  const loadsMessages = chat.foldedSeq == null && !chat.unstarted
  const wakeEarly = useEarlyWake(chat.id, !alive && canCompose && reachable, wakeChat)
  // Approvals keep their normal queue behavior; questions use a separate answer form.
  const turnOpen = chat.status === 'running' || chat.status === 'waiting'
  useChatHaptics({ id: chat.id, open: turnOpen, asks: pendingDecision?.id ?? null, failed: chat.status === 'failed' })
  // A turn can ask for calls, and make ones that were still asked for.
  const turnWasOpen = useRef(false)
  useEffect(() => {
    if (turnWasOpen.current && !turnOpen && activeBotId) void loadSessionGovernance()
    turnWasOpen.current = turnOpen
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [turnOpen])
  const added = useAddedContext(chatApi, chat.id, turnOpen)
  const { usage, setAutoCompact } = useContextUsage(chatApi, chat.id, turnOpen, `${chat.status}|${chat.model ?? ''}`)
  const queue = chat.queue ?? []
  // What rides the next message besides its words: pictures, and elements
  // picked in the browser (attachments.js keeps them per composer).
  const attached = useAttachments(composerKey)
  const localHarness = (capabilities?.harnesses ?? []).find((h) => h.id === chat.harness)
  // Until this view's own read answers, the list the console last had from
  // that device stands in, so the controls are there from the first frame.
  const appCaps = remoteCatalog?.device === chat.executor
    ? remoteCatalog?.caps
    : elsewhere ? lastCapabilities?.(chat.executor) ?? null : null
  useEffect(() => {
    if (!elsewhere) return
    setAppError(null)
    if (!reachable) { setAppError(`Connect to ${where} to choose an App.`); return }
    return readCatalog(
      () => capabilitiesFor(chat.executor).then((caps) => {
        if (!caps) throw new Error('No answer')
        return caps
      }),
      {
        onList: (caps) => { setRemoteCatalog({ device: chat.executor, caps }); setAppError(null) },
        onFail: () => setAppError(`Could not load Apps on ${where}.`),
      },
    )
  }, [elsewhere, chat.executor, reachable, capabilitiesFor, appAttempt, where])
  const appsOnExecutor = elsewhere ? appCaps : capabilities
  const availableApps = (appsOnExecutor?.harnesses ?? []).filter(pickable)
  const replying = turnOpen || Boolean(pendingDecision) || questions.length > 0
  // The computer holds a pick made during a reply until the reply ends.
  const keepsPicks = appsOnExecutor?.chat_next_app === true
  const appSwitch = appSwitchAvailability({
    reachable: canRefresh,
    supported: appsOnExecutor?.chat_app_switch === true,
    busy: busy || savingPermission,
    working: replying,
    keeps: keepsPicks,
    queued: queue.length > 0,
  })
  // Only the executor's App row can decide what its driver carries.
  const attachmentHarness = elsewhere ? appCaps?.harnesses?.find((h) => h.id === chat.harness) : localHarness
  const harness = attachmentHarness ?? localHarness
  // The chat's own account, by name. It never stands in for another one.
  const chatAccount = chatAccountState({
    accountId: chat.appAccountId,
    support: harness && harness.available !== false && (!elsewhere || appCaps) ? accountSupport(harness) : null,
    accounts: accountState.accounts,
    loading: accountState.loading,
    error: accountState.error,
    // A remote Codex catalog omits plan accounts, even for a working chat.
    readable: !paired && reachable && !(elsewhere && chat.harness === 'codex' && !boundAccount),
  })
  const accountName = chatAccountName(chatAccount)
  // A signed-out account cannot be asked, nor one whose machine did not say it can.
  const ownCatalog = planAccount || (chatAccount.state === 'ready' && (!elsewhere || Boolean(appCaps)) && accountSupport(harness).models)
  useEffect(() => { onAccountName?.(accountName) }, [accountName, onAccountName])
  const permissionWords = planAccount ? [] : attachmentHarness?.permission_modes ?? []
  const permissionTitle = permissionWords.some((word) => word?.native) ? 'Mode' : 'Permission'
  const defaultPermission = resolvePermissionWord(permissionWords, attachmentHarness?.default_permission)
  const takesImages = !shared && takesPictures(attachmentHarness, chat.harness)
  useIslandFiles(chat.id, composerKey, { images: takesImages, onError: setError })
  // What this window calls the chat's harness: the daemon's own name when the
  // harness list has a row for it (a plugin harness is only named there),
  // else the id the chat carries.
  const harnessText = harnessLabel(harness ?? chat.harness)
  const accountNotice = chatAccountNotice(chatAccount, harnessText)
  const cloudReady = signedIn(cloud)
  const bound = outgoing(text, attached, { images: takesImages, app: harnessText ?? 'This App', remote: Boolean(elsewhere) }).error
  const hasDraft = text.trim().length > 0 || attached.length > 0
  // A message on its way does not hold back the next: they go in order. Nor
  // does a setting being saved: the message waits for it, out of the box.
  const canDispatch = canCompose && reachable
  const settled = useSettled({ settling: working || savingPermission })
  const canDeliver = hasDraft && canDispatch && !bound
  // An answer is words. RMA's own commands run whatever the App waits for.
  const canSend = canDeliver && (delivery.send === 'answer' ? !attached.length
    : delivery.send != null || (!shared && onlyCommands(text.trim(), ownCommands({ inChat: true, cloud: cloudReady }))))
  // Behind the ones that wait already, once their machine is back.
  const joins = canSend && delivery.send !== 'answer' && waiting.some((row) => !row.why)
    && !onlyCommands(text.trim(), ownCommands({ inChat: true, cloud: cloudReady }))
  const canWait = (canHold && hasDraft && !bound) || joins
  const { runAction, showSend } = chatSendActions(chat, { reachable, hasDraft })
  // A harness that takes a setting while a turn works: the built-ins whose
  // drivers do, and any installed plugin whose own row says its settings are
  // live. The row's word is the fact; this map is not the list of harnesses
  // that can change anything.
  const live =
    LIVE_SETTINGS[chat.harness]
    ?? (harness?.settings_live
      ? { model: true, effort: chat.harness === 'kilo' && harness.honors?.effort === true, fast: false }
      : { model: false, effort: false, fast: false })
  const canChange = shared
    ? { model: false, effort: false, fast: false }
    : planAccount
    ? { model: true, effort: true, fast: false }
    : chat.running
    ? { ...live, model: true }
    : { model: true, effort: true, fast: Boolean(harness?.fast_supported) }
  // The connections on the machine that runs this chat. A paired phone, a chat
  // on an App account and a machine whose RMA is too old have none here, and
  // keep the App's own list.
  const machineModels = paired || chat.appAccountId ? null : connectionsState?.(chatExecutor) ?? null
  const connections = takesConnections(chat.harness, machineModels?.connections) ? machineModels.connections : null
  const sharing = machineModels?.chatgptSharing ?? null
  const sourceId = connections ? connectionOf(chat.endpointId) : null
  const chatSource = sourceId ? connections.find((entry) => entry.id === sourceId) ?? null : null
  // Only the executor has a complete catalog. A remote list that omits
  // the chat's plan connection does not mean it was removed.
  const sourceGone = sourceId && reachable && (!elsewhere || chatSource)
    ? sourceProblem({ app: chat.harness, appName: harnessText, connection: chatSource, sharing, inChat: true })
    : null
  // The catalog row for the chat's model, matched by pick word or by the
  // resolved id a running session reports back - the row either way, so
  // the chip's name never changes when the first turn resolves the id.
  // A connected model has its connection's row, with the efforts it lists.
  const currentModel = sourceId ? connectedModel(connections, sourceId, chat.model) : findModel(models, chat.model)
  const efforts = currentModel?.reasoning_efforts ?? []
  const appModelItems = ownModelRows(models, chat.harness)
  const { items: modelItems } = modelSections({
    app: chat.harness, appName: harnessText, appModels: appModelItems, connections, sharing,
    selected: { model: chat.model, source: chat.endpointId }, inChat: true, canConnect: !web && !elsewhere,
  })
  // What the next message runs on. A pick made during a reply shows at once: the
  // App that is replying finishes, and the picked one takes the next message.
  const nextApp = chat.nextApp ?? null
  const runApp = nextApp?.harness ?? chat.harness
  const changesApp = runApp !== chat.harness
  const runRow = changesApp ? availableApps.find((app) => app.id === runApp) : harness
  const runAppText = changesApp ? harnessLabel(runRow ?? runApp) : harnessText
  const { models: runModels, borrowed: runBorrowed } = changesApp ? nextCatalog : { models, borrowed: borrowedModels }
  // The account the next App was picked with. None is its existing sign-in.
  const nextAccountId = changesApp ? nextApp.appAccountId ?? null : null
  const nextAccounts = useAppAccounts(apiFor, chatExecutor, !paired && reachable && nextAccountId ? runApp : null)
  const nextAccount = nextAccounts.accounts.find((account) => account.id === nextAccountId) ?? null
  // The name from the menu stands in until the machine's list is read again.
  const [pickedAccount, setPickedAccount] = useState(null)
  const nextAccountName = nextAccountId
    ? nextAccount?.label ?? (pickedAccount?.id === nextAccountId ? pickedAccount.name : 'Added account')
    : null
  const runConnections = takesConnections(runApp, machineModels?.connections) ? machineModels.connections : null
  const runPick = nextApp ?? { model: chat.model, endpointId: chat.endpointId }
  const runSourceId = runConnections ? connectionOf(runPick.endpointId) : null
  const runSource = runSourceId ? runConnections.find((entry) => entry.id === runSourceId) ?? null : null
  // The App's row names the default of its existing sign-in, not of an account.
  const runDefault = (changesApp ? nextAccountId : chat.appAccountId)
    ? runBorrowed ? null : runModels.find((row) => row.is_default)?.model
    : runRow?.default_model
  const runModelId = runPick.model ?? runDefault ?? null
  const runModel = runSourceId ? connectedModelName(runConnections, runSourceId, runPick.model) ?? runSource?.name ?? null
    : runModelId ? modelDisplayName(runModels, runModelId, runApp) : null
  const permissionValue = chat.permissionMode ?? chat.permission_mode
  const resolvedPermission = resolvePermissionWord(permissionWords, permissionValue)
  const permissionItems = permissionChoices(permissionWords, resolvedPermission ?? defaultPermission)
  // A chat of another App says so while its permission is not known.
  const permissionNote = permissionValue ? null : chat.permissionNote ?? null
  const permissionLabel = permissionNote ?? permissionModeLabel(
    permissionWords,
    permissionValue,
    attachmentHarness?.default_permission,
  )
  // The chat's own permission shows as soon as the chat does. Picking another
  // waits for the App's list, and for the account the chat runs on.
  const showsPermission = !planAccount && (attachmentHarness
    ? permissionItems.length > 0 && Boolean(permissionValue || !waitingForBoundAccount)
    : Boolean(permissionValue))
  const canPickPermission = !shared && permissionItems.length > 0 && !waitingForBoundAccount && reachable && !savingPermission
  const canRevert = !paired && !bot && reachable && Boolean(chat.workspace)
  // The effort and Fast of the model on screen, or null where they cannot be
  // changed here.
  const effortChoice = !changesApp && canChange.effort && efforts.length
    ? { tiers: efforts, value: chat.effort, set: (effort) => saveChatOptions({ effort }) } : null
  const fastChoice = !changesApp && canChange.fast && harness?.fast_supported === true
    ? { on: Boolean(chat.fast), set: (fast) => saveChatOptions({ fast }) } : null
  const pickersRef = useRef(null)
  useRowGlide(pickersRef, [runApp, nextAccountName, runModel, effortChoice && chat.effort, permissionLabel].join('\n'))
  // The / and @ menus, asking the machine that runs this chat.
  const menus = useComposerMenus({
    text,
    setText,
    inputRef,
    harness: chat.harness,
    sessionId: chat.id,
    deviceId: elsewhere ? chat.executor : null,
    inChat: true,
    cloudReady,
    enabled: canCompose && reachable && !shared,
    choicesFor: (arg) => {
      if (arg === 'model') return modelChoices(modelItems)
      if (arg === 'effort') return efforts.map((e) => ({ id: e }))
      if (arg === 'fast') return [{ id: 'on' }, { id: 'off' }]
      if (arg === 'permission' || arg === 'permissions') return permissionWords.map((w) => ({ id: w.w, name: w.l }))
      return []
    },
    // The same pickers and saves as the controls under the message.
    panel: {
      revert: canRevert ? () => setRevertModal({ turn: null }) : null,
      copy: lastAnswer(chat) ? () => void control(() => runCommand({ name: 'copy' }), { lockComposer: false }) : null,
      export: canCopyChat(chat) ? () => void control(() => runCommand({ name: 'export' }), { lockComposer: false }) : null,
      newChat: () => void runCommand({ name: 'new' }),
      model: canChange.model && (appModelItems.length || connections) ? { value: runModel ?? 'Default model', open: () => openModelPicker()() } : null,
      effort: effortChoice,
      fast: fastChoice,
      permission: !changesApp && canPickPermission ? { value: permissionLabel, open: () => togglePicker('permission')() } : null,
    },
  })

  // The App's guess at the next message, in the empty box until a turn starts.
  const [dismissedSuggestion, setDismissedSuggestion] = useState(null)
  const suggestion = offeredSuggestion({
    suggestion: chat.suggestion, dismissed: dismissedSuggestion, app: harness, text,
    attachments: attached.length, queued: queue.length + (held?.length ?? 0),
    busy: replying, writable: canCompose && reachable && !blocked && !bot?.deleted,
  })
  const takeSuggestion = () => {
    if (!suggestion) return
    setText(suggestion.text)
    // At once: iOS opens its keyboard only from inside the tap.
    inputRef.current?.focus()
    requestAnimationFrame(() => {
      const field = inputRef.current
      field?.setSelectionRange(field.value.length, field.value.length)
    })
  }

  // The browser pane's "attach to the chat" lands here: appended to the
  // draft, then the focus comes back so the user keeps writing. Claimed
  // again on focus, so the focused composer wins when panes split.
  const attach = (snippet) => {
    setText((t) => (t ? `${t}\n\n${snippet}` : snippet))
    requestAnimationFrame(() => focusAtEnd(inputRef.current))
  }
  // Both claims belong to this composer and end with it: a chat that closed
  // must not take the browser's text or pictures. A new claim releases the
  // one it replaces, so only the latest is outstanding.
  const claims = useRef({ text: null, pictures: null })
  const claimText = (active = true) => {
    claims.current.text?.()
    claims.current.text = claimInserter(attach, composerKey, inputRef, active)
  }
  // The browser's pictures go to the composer the user is in, like its text
  // (claimInserter): this one while it is the focused pane's, or the moment
  // its text gains focus.
  const claimPictures = () => {
    if (shared) return
    claims.current.pictures?.()
    claims.current.pictures = setFocusedComposer(composerKey)
  }
  useEffect(() => {
    claimText(focused)
    if (focused) claimPictures()
    return () => {
      claims.current.text?.()
      claims.current.pictures?.()
      claims.current = { text: null, pictures: null }
    }
  }, [focused, composerKey])
  const attachInput = useAttachInput(composerKey, {
    enabled: takesImages,
    disabled: !canCompose || !reachable || working || shared,
    onError: setError,
    refuse: takesImages ? null : takesNoPictures(harnessText ?? 'This app'),
    inputRef, setText, workspace: chat.workspace ?? null,
    deviceId: chat.executor || thisDevice, projectId: elsewhere ? null : undefined,
    work: gitPlace ? { api: placeApi, folder: chat.workspace, machine: where } : null,
    chats: menus.otherChats, onChat: menus.mentionChat,
    onReference: chat.workspace ? () => menus.begin('@') : null,
  })

  const copyConversation = async ({ conversationOnly = false } = {}) => {
    const copy = chatMarkdown(chat, { harnesses: (elsewhere ? appCaps : capabilities)?.harnesses ?? capabilities?.harnesses, conversationOnly })
    if (!copy) throw new Error('Nothing to copy in this chat.')
    if (!navigator.clipboard?.writeText) throw new Error('Could not copy: this window has no clipboard.')
    await navigator.clipboard.writeText(copy.text)
    setSlashNote(copiedLine(copy))
  }

  // An RMA command from the composer, run here before the rest of
  // the message goes: the same paths the pickers and buttons take.
  const runCommand = async ({ name: typed, action, arg }) => {
    // An App's own word for an action (/clear, /models, /thinking) runs the
    // action it names.
    const name = action ?? typed
    if (name === 'new') {
      if (bot) bot.onStartFresh()
      else requestApp('new-chat', { chatId: chat.id })
      return
    }
    if (name === 'help' || name === 'status') {
      setSlashDialog(name)
      return
    }
    if (name === 'changes') {
      openChanges(chat.id)
      return
    }
    if (ACTION_TARGETS[name]) {
      const target = ACTION_TARGETS[name]
      if (target.view) requestApp('view', { id: target.view })
      else openPopup('settings', { section: target.settings })
      return
    }
    if (name === 'export') return copyConversation()
    if (name === 'copy') {
      const words = lastAnswer(chat)
      if (!words) throw new Error('There is no answer to copy yet.')
      if (!navigator.clipboard?.writeText) throw new Error('Could not copy: this window has no clipboard.')
      await navigator.clipboard.writeText(words)
      setSlashNote('Copied the last answer.')
      return
    }
    if (name === 'model' || name === 'effort' || name === 'permissions') {
      if (!arg && name !== 'effort') throw new Error(`/${name} needs a choice - pick one from its menu`)
      const typed = name === 'model' ? typedModel({
        items: modelItems, connections, source: chat.endpointId, word: arg,
        app: chat.harness, appName: harnessText, sharing, inChat: true,
      }) : null
      if (typed?.problem) throw consoleError(typed.problem)
      if (typed && (nextApp || waitsForReply(typed.source) || (connections && connectionOf(typed.source) !== sourceId))) {
        await pickModel(typed)
        return
      }
      if (typed) arg = typed.model
      if (name === 'effort') arg = typedEffort(arg, effortChoice?.tiers, runModel ?? 'The default model')
      const key = { model: 'model', effort: 'effort', permissions: 'permissionMode' }[name]
      await updateChatSettings(chat.id, { [key]: arg })
      if (name === 'permissions') keepPermission(arg)
      else keepForBot({ [key]: arg })
    } else if (name === 'fast') {
      await updateChatSettings(chat.id, { fast: arg ? arg.toLowerCase() === 'on' : !chat.fast })
    } else if (name === 'stop') {
      await stopChat(chat.id)
    } else if (name === 'resume') {
      await resumeChat(chat.id)
    } else if (name === 'rename') {
      if (!arg) throw new Error('/rename needs a name: /rename "New name"')
      await renameChat(chat.id, arg)
    } else if (name === 'sync' || name === 'cloud') {
      await syncChat(chat.id)
    }
  }

  // The message as it goes: RMA's commands leave it, and what remains goes to
  // the harness with the chats it points at, its pictures, and the picked
  // elements' words. One that can't carry what is attached is refused here,
  // before any command runs.
  const readMessage = (words, items) => {
    // The words go to the teammate's App as they are.
    if (shared) return { run: [], message: words.trim(), pointed: [], attachments: [] }
    // A command this App can only run in its terminal is refused with the
    // reason.
    const refused = refusalFor(words.trim(), menus.commands, { app: harnessText, listed: menus.listed })
    if (refused) throw new Error(refused)
    const { run, text: message } = takeCommands(words.trim(), [
      ...ownCommands({ inChat: true, cloud: cloudReady }),
      ...menus.appCommands,
    ])
    const payload = outgoingOrThrow(message, items, {
      images: takesImages,
      app: harnessText ?? 'This app',
      remote: Boolean(elsewhere),
    })
    return { run, message: payload.text, pointed: mentionedChats(message, knownChats(chats, sessions)), attachments: payload.attachments }
  }

  useEffect(() => {
    let cancelled = false
    setCatalog(NO_CATALOG)
    if (waitingForBoundAccount) {
      return
    }
    if (!canChange.model && !canChange.effort) {
      return
    }
    // A failed read is asked again until it answers (catalog-read.js); until
    // then the picker is empty rather than waiting on a read that is not
    // coming.
    const stopModels = readCatalog(
      () => accountModels({
        accountId: chat.appAccountId,
        support: { models: ownCatalog },
        plan: planAccount,
        own: () => apiFor(chatExecutor).appAccountModels(chat.harness, chat.appAccountId),
        existing: () => modelsFor(chat.harness, chatExecutor),
      }),
      {
        onList: (catalog) => {
          if (cancelled) return
          setCatalog(catalog)
        },
        onFail: () => {
          if (cancelled) return
          setCatalog(NO_CATALOG)
        },
      },
    )
    return () => {
      cancelled = true
      stopModels()
    }
    // The fetch also follows the connection and the executor, so a chat that
    // synced to a machine does not keep the catalog of where it ran before.
    // A failed call (a restarting daemon, a machine briefly offline, an App
    // slow to list) is asked again by readCatalog instead of sticking an
    // empty list for the view's lifetime. An empty answer is not cached
    // (modelsFor), so a retry is cheap.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chat.harness, chat.appAccountId, ownCatalog, waitingForBoundAccount, accountState.loading,
    connection.state, elsewhere ? chat.executor : null])
  useEffect(() => {
    if (paired || chat.appAccountId || !reachable || connection.state !== 'connected') return
    // Quiet on failure: the chat runs on without the list, and the Models tab
    // is where a failed read is explained.
    connectionsFor?.(chatExecutor)?.catch(() => {})
  }, [paired, chat.appAccountId, reachable, connection.state, chatExecutor, connectionsFor])
  // The picked App's own models, while the chat still runs on the other one.
  const nextPlan = nextAccount?.auth_kind === CHATGPT_PLAN
  const nextListsAccounts = accountSupport(runRow).models
  useEffect(() => {
    setNextCatalog(NO_CATALOG)
    if (!changesApp || nextAccounts.loading) return
    let cancelled = false
    const stop = readCatalog(
      () => accountModels({
        accountId: nextAccountId,
        support: { models: nextListsAccounts },
        plan: nextPlan,
        own: () => apiFor(chatExecutor).appAccountModels(runApp, nextAccountId),
        existing: () => modelsFor(runApp, chatExecutor),
      }),
      {
        onList: (catalog) => { if (!cancelled) setNextCatalog(catalog) },
        onFail: () => { if (!cancelled) setNextCatalog(NO_CATALOG) },
      },
    )
    return () => {
      cancelled = true
      stop()
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [changesApp, runApp, connection.state, chatExecutor, nextAccountId, nextAccounts.loading, nextPlan, nextListsAccounts])

  const hidePicker = () => dismiss(picker?.kind)
  const composerMenu = {
    onClose: hidePicker,
    opener: picker?.opener,
    place: 'above',
    leaving: pickerLeaving,
  }
  // `part` is where the keyboard starts in that menu: the effort, or else the models.
  const openModelPicker = ({ reveal = false, part = null } = {}) => (event) => {
    // A server can have gone since the last look; the list on hand shows
    // meanwhile.
    if (connections && picker?.kind !== 'model') refreshConnections(chatExecutor).catch(() => {})
    if (!reveal) return togglePicker('model', { part })(event)
    const opener = composerOpener(composerBoxRef.current, 'model')
    if (!opener) return false
    cancelExit()
    setPicker({ kind: 'model', opener, reveal })
    return true
  }
  const openModels = (at = null) => {
    cancelExit()
    setPicker(null)
    setConnecting({ at })
  }
  // What was just added is what the chat runs on next, like any other pick. A
  // plan lists its models a moment later, and is picked then.
  const [arriving, setArriving] = useState(null)
  const offerAdded = (added) => {
    setConnecting(null)
    setArriving(null)
    if (voiceOnly(added)) return
    const model = openingModel(added)
    const problem = sourceProblem({ app: runApp, appName: runAppText, connection: added, sharing, inChat: true })
    if (problem) setError(`${added.name} was added, but this chat can't use it. ${problem}`)
    else if (model) void pickModel({ model, source: added.id })
    else setArriving(added.id)
  }
  useEffect(() => {
    const model = arriving && openingModel(connections?.find((entry) => entry.id === arriving) ?? {})
    if (model) void pickModel({ model, source: arriving })
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [arriving, connections])
  const modelName = (id) => sourceId ? connectedModelName(connections, sourceId, id) : modelDisplayName(models, id, chat.harness)
  const togglePicker = (kind, more = null) => (event) => {
    const isSame = picker != null && picker.kind === kind
    if (isSame) {
      dismiss(kind)
      return true
    }
    const anchor = composerOpener(composerBoxRef.current, kind, event?.currentTarget)
    if (!anchor) return false
    cancelExit()
    setPicker({ ...more, kind, opener: anchor })
    return true
  }
  const closeApps = () => {
    setManagingHarnesses(null)
    accountState.refresh()
    if (elsewhere) setAppAttempt((attempt) => attempt + 1)
  }

  // In a bot's conversation the App, the model and the effort are the bot's:
  // what is picked here is what its later conversations and routines run on.
  function keepForBot(change) {
    if (!bot?.onRun) return
    const now = { app: runApp, account: changesApp ? nextAccountId : chat.appAccountId, model: runPick.model, source: runPick.endpointId, effort: chat.effort }
    bot.onRun(chatRun({ ...now, ...change }, runModels))
  }

  // The next new chat, bot or automation starts with it. A bot keeps it too.
  function keepPermission(word) {
    rememberPermission(chat.harness, word, permissionWords)
    const mode = botPermission({ id: chat.harness, permission_modes: permissionWords }, word)
    if (mode) bot?.onRun?.({ permission_mode: mode })
  }

  async function saveChatOptions(settings, { finish = false } = {}) {
    if (finish) {
      cancelExit()
      setPicker(null)
      setBusy(true)
    }
    setError(null)
    try {
      await updateChatSettings(chat.id, settings)
      if ('model' in settings || 'effort' in settings) keepForBot(settings)
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason))
    } finally {
      if (finish) setBusy(false)
    }
  }

  const changeSettings = (settings) => saveChatOptions(settings, { finish: true })

  // Model and source move together in one request. The App restarts on the new
  // source and reads the same conversation.
  async function moveToSource({ model, source }) {
    // The daemon restarts an idle App itself. What it refuses stays refused: a
    // turn may have begun elsewhere, and stopping the chat would end it.
    await setChatEndpoint(chat.id, connectionOf(source) ?? APP_SOURCE, chatExecutor, model || null)
  }

  // Some Apps take another of their own models in the middle of a reply. Any
  // other change is kept, and made when the reply ends.
  const waitsForReply = (source) => replying && !planAccount
    && (connectionOf(source) !== sourceId || Boolean(chat.endpointId) || harness?.settings_live === true || !LIVE_SETTINGS[chat.harness])
  const pickModel = async ({ model, source }) => {
    setArriving(null)
    const later = nextApp || waitsForReply(source)
    // An older machine's list has no sources: its pick is a model alone.
    if (!later && (!connections || connectionOf(source) === sourceId)) return changeSettings({ model })
    cancelExit()
    setPicker(null)
    setBusy(true)
    setError(null)
    try {
      if (!later) await moveToSource({ model, source })
      else if (keepsPicks) await setNextApp(chat.id, {
        harness: runApp, endpointId: connectionOf(source), model, appAccountId: connectionOf(source) ? null : nextApp?.appAccountId ?? null,
      })
      else throw consoleError('Update RMA on the computer running this chat to change this during a reply.')
      keepForBot({ model, source })
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setBusy(false)
    }
  }
  // What puts a failing source right, beside the reason it gives.
  const repair = sourceGone ? sourceRepair(chatSource, chat.harness) : null
  const overLimit = !turnOpen && hitPlanLimit(chatSource, chat.timeline)
  const retryRun = useRef(null)
  useEffect(() => () => retryRun.current?.abort(), [])
  const retrySource = async () => {
    if (retrying) return
    const run = new AbortController()
    retryRun.current = run
    setRetrying(true)
    setError(null)
    try {
      const listed = chatSource.models?.some((entry) => entry.id === chat.model)
      const { check_id: id } = await chatApi.startConnectionCheck({ connectionId: chatSource.id, model: listed ? chat.model : null })
      await followCheck(() => chatApi.connectionCheck(id, { signal: run.signal }), () => {}, { signal: run.signal })
      await refreshConnections(chatExecutor)
    } catch (err) {
      if (!run.signal.aborted) setError(errorCopy(err))
    } finally {
      if (!run.signal.aborted) setRetrying(false)
    }
  }
  // With no reply running the chat moves now. During one the pick waits for its
  // end, and going back to the App that is replying takes the pick back.
  const switchApp = (id, appAccountId = null) => {
    setArriving(null)
    cancelExit()
    setPicker(null)
    void control(() => {
      if (id === chat.harness) return setNextApp(chat.id, null)
      if (replying || nextApp) return setNextApp(chat.id, { harness: id, appAccountId })
      return switchChatApp(chat.id, chat.harness, id, appAccountId)
    }).then((switched) => {
      if (!switched || !bot?.onRun) return
      bot.onRun(id === chat.harness
        ? chatRun({ app: id, account: chat.appAccountId, model: chat.model, source: chat.endpointId, effort: chat.effort }, models)
        : chatRun({ app: id, account: appAccountId }))
    })
  }
  const roomOf = useAppRoom(apiFor, chatExecutor, !paired && reachable && ['harness', 'app-account'].includes(picker?.kind))
  // An App with accounts of its own asks which one takes over. The App menu
  // stays open while the machine answers, and an App without any just switches.
  const planHere = hasTauri && !isMobile && !web && !elsewhere
  const accountsAsk = useRef(null)
  useEffect(() => () => accountsAsk.current?.abort(), [])
  // Closing the menu any other way takes the question back too.
  useEffect(() => { if (!picker?.checking) accountsAsk.current?.abort() }, [picker])
  const chooseApp = async (id) => {
    const row = availableApps.find((app) => app.id === id)
    const { act, rechosen } = appPick(id, {
      chatApp: chat.harness, nextApp,
      accounts: appsOnExecutor?.app_account_choice === true && accountSupport(row).supported,
    })
    if (act === 'close') return hidePicker()
    if (act !== 'ask') return switchApp(id)
    accountsAsk.current?.abort()
    const ask = new AbortController()
    accountsAsk.current = ask
    const { opener } = picker
    setPicker({ kind: 'harness', opener, checking: id })
    try {
      const { accounts } = await apiFor(chatExecutor).appAccounts(id, ask.signal)
      if (ask.signal.aborted) return
      const choice = savedAccountChoice(accounts, rechosen ? nextAccountId : null, { planHere })
      if (choice) setPicker({ kind: 'app-account', opener, app: id, choice, rechosen })
      else if (rechosen) hidePicker()
      else switchApp(id)
    } catch (err) {
      if (ask.signal.aborted) return
      hidePicker()
      setError(`Could not check the ${harnessLabel(row)} accounts, so the App was not switched. ${errorCopy(err)}`)
    }
  }
  const chooseAppAccount = (id) => {
    const accountId = pickedAccountId(id)
    // The same account again keeps the model picked with it.
    if (picker.rechosen && accountId === nextAccountId) return hidePicker()
    setPickedAccount({ id: accountId, name: picker.choice.items.find((item) => item.id === id)?.name })
    switchApp(picker.app, accountId)
  }
  const leaveApps = () => {
    accountsAsk.current?.abort()
    hidePicker()
  }
  // The keyboard and the palette offer the App's own models.
  const chooseOwnModel = (id) => {
    void pickModel({ model: id, source: APP_SOURCE })
    return true
  }

  useLayoutEffect(() => {
    const el = scrollRef.current
    if (!el) return
    followLatest.current = true
    scrolledTo.current = 0
    jumpingTo.current = null
    const keepLatest = () => {
      if (followLatest.current) el.scrollTop = el.scrollHeight
    }
    // Follow streaming content and composer/keyboard resizing only if the
    // reader hasn't scrolled away. A new question has its own jump action.
    keepLatest()
    const ro = new ResizeObserver(keepLatest)
    ro.observe(el)
    // Its padding too: on a phone that is the room the message box takes.
    if (threadRef.current) ro.observe(threadRef.current, { box: 'border-box' })
    window.addEventListener(KEYBOARD_EVENT, keepLatest)
    return () => {
      ro.disconnect()
      window.removeEventListener(KEYBOARD_EVENT, keepLatest)
    }
  }, [chat.id])

  const launch = useRef(null)
  useLayoutEffect(() => {
    if (launch.current?.id !== chat.id) launch.current = dockComposer(composerBoxRef.current, chat.id)
  }, [chat.id])
  useLayoutEffect(() => {
    if (!firstPrompt || !launch.current) return
    liftPrompt(threadRef.current, launch.current)
    launch.current = null
  }, [firstPrompt?.id])

  const settleAtLatest = (el) => {
    jumpingTo.current = null
    followLatest.current = true
    el.scrollTop = el.scrollHeight
  }
  const goToLatest = () => {
    const el = scrollRef.current
    if (!el) return
    if (!phone) inputRef.current?.focus({ preventScroll: true })
    if (!motionAllowed()) return settleAtLatest(el)
    const start = jumpStart(el)
    if (start != null) el.scrollTop = start
    const end = el.scrollHeight - el.clientHeight
    jumpingTo.current = end
    el.scrollTo({ top: end, behavior: 'smooth' })
  }

  const scrollToQuestion = () => {
    const question = Array.from(threadRef.current?.querySelectorAll('[data-live-question]') ?? [])
      .find((node) => node.dataset.liveQuestion === pendingQuestion?.id)
    if (!question) return
    followLatest.current = false
    question.scrollIntoView({ block: 'start' })
  }

  useLayoutEffect(() => {
    // When the question takes more than the space left above the composer,
    // start at the prompt, not the last answer.
    if (pendingQuestion && followLatest.current) scrollToQuestion()
  }, [pendingQuestion?.id])

  useLayoutEffect(() => {
    if (!focused || !searchMessage?.message) return
    const item = threadRef.current?.querySelector(`[data-search-message="${CSS.escape(searchMessage.message)}"]`)
    if (!item) return
    followLatest.current = false
    item.scrollIntoView({ block: 'center' })
    // Only a search jump draws the ring: it lasts until focus leaves the
    // message or the message is clicked.
    const clearReveal = () => {
      delete item.dataset.searchReveal
      item.removeEventListener('blur', clearReveal)
      item.removeEventListener('pointerdown', clearReveal)
    }
    item.dataset.searchReveal = ''
    item.addEventListener('blur', clearReveal)
    item.addEventListener('pointerdown', clearReveal)
    item.focus({ preventScroll: true })
    onSearchMessageRevealed?.()
  }, [focused, searchMessage, rail, onSearchMessageRevealed])
  useComposerCursor(inputRef, viewRef, { id: chat.id, focused, phone, held: Boolean(searchMessage?.message) })

  const resumeForSend = async () => {
    if (!alive && chat.resumable) {
      try {
        await resumeChat(chat.id)
      } catch (err) {
        // Another device may have resumed the chat just before this send.
        if (!/already running/i.test(err?.message ?? '')) throw err
      }
    }
  }

  // `way` is 'prompt', 'queue', 'steer' or 'dismiss' (a steer that drops the
  // open question).
  const deliver = (id, way, { message, pointed, attachments }) => {
    const { way: by, requestId } = outbox.asking(id, way)
    if (by === 'queue') return queueMessage(chat.id, message, pointed, attachments, { requestId })
    if (by === 'prompt') return sendPrompt(chat.id, message, pointed, attachments, { requestId })
    return steerMessage(chat.id, message, pointed, attachments, { dismissQuestions: by === 'dismiss', requestId })
  }

  // The message as the answer: to the App, or to the question on the card when
  // the App takes its questions together.
  const answerQuestion = async (message) => {
    const { item, model } = openQuestion
    const result = answerWith(model, questionDrafts.read(item.id), message)
    if (!result) throw consoleError('This question takes only the answers it lists.')
    if (result.draft) {
      questionDrafts.write(item.id, () => result.draft)
      requestAnimationFrame(scrollToQuestion)
      return
    }
    await answerDecision(item.id, result.reply ?? submitQuestion(model, result.answers))
    questionDrafts.clear(item.id)
  }

  // Sends one held message. Read through the ref, so one that waited for the
  // message before it meets the chat as it is by then.
  const dispatch = useRef(null)
  dispatch.current = async ({ id, text: words, items, way: chosen }, { behind }) => {
    outbox.note(id, { place: chat.foldedSeq == null ? null : placeIn({ timeline: chat.timeline, queue }) })
    const { run, ...message } = readMessage(words, items)
    for (const command of run) await runCommand(command)
    if (!message.message && !message.attachments.length) return
    const way = chosen === 'dismiss' && pendingQuestion ? 'dismiss' : followUpDelivery(delivery, chosen, behind)
    if (!way) throw consoleError('This question takes only the answers it lists.')
    outbox.note(id, { said: message.message, going: way })
    if (way === 'answer') return answerQuestion(message.message)
    await resumeForSend()
    await deliver(id, way, message)
  }
  const goOut = async (sent) => {
    followLatest.current = true
    setError(null)
    setSlashNote(null)
    const { why } = await sent
    if (why) setError({ text: why })
  }
  const work = async (message, order) => {
    await settled()
    return dispatch.current(message, order)
  }

  // The words leave the box with the key press, and are the outbox's from then
  // on: whatever becomes of them, the box is for the next message.
  // A held message that is changed goes back to its place among the others.
  const editedPlace = useRef(null)
  useEffect(() => { if (!text) editedPlace.current = null }, [text])
  const holdMessage = () => {
    try {
      const { run, ...message } = readMessage(text, attached)
      if (run.length) throw new Error(joins ? 'This command can go once the messages above have gone.' : `${blockedDevice} has to be online for a command.`)
      if (message.attachments.length) throw new Error(joins ? 'Attachments can go once the messages above have gone.' : `Attachments can be sent once ${blockedDevice} is online.`)
      const before = editedPlace.current?.chat === chat.id ? editedPlace.current.before : null
      waitingMessages.hold({ chat: chat.id, account: cloud.account.id, words: text, text: message.message, pointed: message.pointed, before })
      editedPlace.current = null
    } catch (err) {
      return setError({ text: sendProblem(err) })
    }
    haptic('confirm')
    setError(null)
    advanceComposerDraft(composerKey)
    setText('')
  }
  const send = async (chosen = null) => {
    if (canWait && chosen !== 'dismiss') return holdMessage()
    if (!(chosen === 'dismiss' ? canDeliver : canSend)) return
    try {
      readMessage(text, attached)
    } catch (err) {
      setError({ text: sendProblem(err) })
      return
    }
    haptic('confirm')
    advanceComposerDraft(composerKey)
    const { id } = outbox.take(composerKey, { way: chosen })
    await goOut(outbox.send(id, work))
  }
  const sendAgain = ({ id }) => goOut(outbox.retry(composerKey, id, work))
  const editHeld = ({ id }) => {
    advanceComposerDraft(composerKey)
    const at = waiting.findIndex((each) => each.id === id)
    if (at >= 0) {
      editedPlace.current = { chat: chat.id, before: waiting[at + 1]?.id ?? null }
      setText(waiting[at].words)
      waitingMessages.drop(id)
      inputRef.current?.focus()
      return
    }
    if (outbox.edit(composerKey, id)) inputRef.current?.focus()
  }

  // The chat shows it now, whether or not an answer came for it.
  const arrived = held.find((message) => (message.state === 'sent' || (message.state === 'failed' && message.unsure))
    && hasArrived(message, { timeline: chat.timeline, queue }))?.id
  useEffect(() => { if (arrived) outbox.drop(composerKey, arrived) }, [composerKey, arrived])
  // On its way: shown where it will stand, until the chat itself shows it.
  const onItsWay = held.filter((message) => message.state !== 'failed' && message.going !== 'answer'
    && message.said !== '' && !(message.said != null && hasArrived(message, { timeline: chat.timeline, queue })))
  const queues = (message) => message.going === 'queue' || (!message.going && message.way === 'queue' && (turnOpen || message.id !== onItsWay[0].id))
  const toQueue = onItsWay.filter(queues)
  const toChat = onItsWay.filter((message) => !queues(message))

  // The context card's Compact: the App's own /compact, sent beside the
  // draft, which stays as it is. Only for an App that runs it here.
  const canSummarize = canCompose && canRunCommand('compact', menus.commands)
  const summarizeWait = !reachable ? 'Available when this chat is connected.'
    : turnOpen || pendingQuestion ? `Available when ${harnessText ?? 'the App'} finishes this reply.`
      : busy ? 'Available in a moment.' : null
  const summarizeChat = () => control(async () => {
    followLatest.current = true
    await resumeForSend()
    await sendPrompt(chat.id, '/compact', [], [])
  })

  const answer = async (decisionId, choice) => {
    haptic('confirm')
    setBusy(true)
    setError(null)
    try {
      await answerDecision(decisionId, choice)
    } catch (err) {
      setError(err.message ?? String(err))
    } finally {
      setBusy(false)
    }
  }

  const control = async (action, { report = setError, lockComposer = true } = {}) => {
    // Run controls can settle while a send is still pending. They must not
    // change the composer's busy flag or hide a send error.
    if (lockComposer) setBusy(true)
    report(null)
    try {
      await action()
      return true
    } catch (err) {
      report(err?.message ?? String(err))
      return false
    } finally {
      if (lockComposer) setBusy(false)
    }
  }
  const headerControl = (action) => control(action, { report: setHeaderError, lockComposer: false })
  const handleRefresh = async () => {
    if (!canRefresh || refreshInFlight.current) return
    refreshInFlight.current = true
    setRefreshing(true)
    try {
      await headerControl(() => refreshChat(chat.id))
    } finally {
      refreshInFlight.current = false
      setRefreshing(false)
    }
  }
  const runControl = (action) => control(action, { report: setRunError, lockComposer: false })
  const interruptReply = () => runControl(() => interruptChat(chat.id))
  const endRun = () => runControl(() => stopChat(chat.id))

  // The keyboard acts on the focused pane's chat (keyboard.jsx). A key
  // whose action can't happen here - no running turn to interrupt, no
  // model list - falls through untouched.
  const changePermission = async (id) => {
    if (!canPickPermission) return
    setPicker(null)
    setSavingPermission(true)
    setError(null)
    try {
      await updateChatSettings(chat.id, { permissionMode: id })
      keepPermission(id)
    } catch (err) {
      setError(err?.message ?? String(err))
    } finally {
      setSavingPermission(false)
    }
  }
  useShortcut(
    'focus-composer',
    () => {
      const el = inputRef.current
      if (!el || el.disabled) return false
      el.focus()
    },
    focused,
  )
  useShortcut(
    'interrupt',
    () => {
      if (runAction !== 'interrupt') return false
      interruptReply()
    },
    focused,
  )
  useShortcut(
    'stop',
    () => {
      if (runAction !== 'interrupt') return false
      endRun()
    },
    focused,
  )
  useShortcut('chat-terminal', () => showTerminal(!terminalOpen), focused && Boolean(chat.workspace) && !paired)
  useShortcut('pick-model', () => canChange.model && (appModelItems.length || connections) ? openModelPicker()() : false, focused)
  useShortcut('pick-harness', () => (shared ? false : togglePicker('harness')()), focused)
  useShortcut('pick-effort', () =>
    effortChoice ? openModelPicker({ part: 'effort' })() : false, focused)
  useShortcut('pick-permission', () => canPickPermission ? togglePicker('permission')() : false, focused)
  useShortcut(
    'toggle-fast',
    () => {
      if (!canChange.fast || !harness?.fast_supported) return false
      saveChatOptions({ fast: !chat.fast })
    },
    focused,
  )
  useModelSwitches((i) => {
    if (!canChange.model || !runModels[i]) return false
    chooseOwnModel(runModels[i].model)
  }, focused)
  usePaletteSource(
    'model',
    () =>
      canChange.model && runModels.length
        ? {
            title: 'Switch model',
            items: runModels.map((m) => ({
              id: m.model,
              name: prettyModelName(m.display_name ?? m.model, runApp),
            })),
            selectedId: runSourceId ? null : findModel(runModels, runPick.model)?.model ?? runPick.model,
            choose: chooseOwnModel,
          }
        : null,
    focused,
  )
  usePaletteSource(
    'effort',
    () =>
      canChange.effort && efforts.length
        ? {
            title: 'Set effort',
            items: efforts.map((e) => ({ id: e, name: e })),
            selectedId: chat.effort,
            choose: (id) => changeSettings({ effort: id }),
          }
        : null,
    focused,
  )
  usePaletteSource(
    'permission',
    () =>
      canPickPermission
        ? {
            title: 'Set permission',
            items: permissionItems,
            selectedId: resolvedPermission ?? defaultPermission,
            choose: changePermission,
          }
        : null,
    focused,
  )
  useShortcut('steer', () => {
    if (!canSend && !canWait) return false
    return send('queue')
  }, focused)
  // Keep the draft and queue unchanged if a picture can't be recovered
  // or the queued message already started on another device.
  const pullBack = (message) => {
    if (busy || !reachable) return
    return control(async () => {
      const pictures = await picturesOf(message)
      await removeQueued(chat.id, message.id)
      advanceComposerDraft(composerKey)
      if (message.text) setText((typed) => (typed.trim() ? `${message.text}\n${typed}` : message.text))
      for (const picture of pictures) addAttachment(picture, composerKey)
      inputRef.current?.focus()
    })
  }
  const steerLabel = turnOpen
    ? INTERRUPT_STEER.has(chat.harness)
      ? 'Interrupt + send'
      : 'Steer into the running turn'
    : 'Send now'
  // The row's Steer button says what it will do: steer, interrupt and
  // send (one process per prompt), or simply send when nothing runs.
  const steerButton = turnOpen ? (INTERRUPT_STEER.has(chat.harness) ? 'Interrupt + send' : 'Steer') : 'Send now'
  const hintQueue = useHint('steer')
  const hintModel = useHint('pick-model')
  const hintPermission = useHint('pick-permission')

  const renderRailItem = (item) => (
    <ComponentBoundary key={item.id} label="Transcript item">
      <RenderPart render={() => drawRailItem(item)} />
    </ComponentBoundary>
  )

  // A paired phone gets a chat's words only, so there is nothing to fill in.
  // Held under a finger, a message offers what can be done with it.
  const messagePress = useMessagePress(isMobile, ({ id, element, link }) => {
    const item = chat.timeline.find((entry) => entry.id === id && entry.kind === 'message')
    if (!item?.text) return false
    setPressed({ item, element, link })
  })
  const showNote = (said) => {
    setSlashNote(said)
    setTimeout(() => setSlashNote((now) => (now === said ? null : now)), 2000)
  }
  const copyWords = (words, said) => headerControl(async () => {
    if (!navigator.clipboard?.writeText) throw new Error('Could not copy: this window has no clipboard.')
    await navigator.clipboard.writeText(words)
    showNote(said)
  })
  const startSelecting = (element) => {
    endSelecting.current?.()
    setSlashNote(SELECT_HINT)
    endSelecting.current = selectWords(element, () => {
      endSelecting.current = null
      setSlashNote((now) => (now === SELECT_HINT ? null : now))
    })
  }
  const pressedItems = () => {
    const { item, element, link } = pressed
    const mine = item.role === 'user' && !item.origin && !paired
    const edit = mine ? canRewindMessage(chat, item, { thisDevice, allowRemote: reachable }) : null
    return [
      { label: 'Copy', icon: <Copy size={20} />, onSelect: () => copyWords(item.text, 'Copied the message.') },
      ...(link ? [{ label: 'Copy link', icon: <LinkSimple size={20} />, onSelect: () => copyWords(link, 'Copied the link.') }] : []),
      // After the menu has given the focus back, which would open the keyboard.
      { label: 'Select text', icon: <CursorText size={20} />, onSelect: () => setTimeout(() => startSelecting(element), 0) },
      ...(edit?.allowed ? [{ label: 'Edit in a new chat', icon: <PencilSimple size={20} />, disabled: Boolean(rewindingId), onSelect: () => editInNewChat(item) }] : []),
    ]
  }
  const queuedItems = (message) => [
    { label: 'Edit', icon: <PencilSimple size={20} />, disabled: busy || !reachable, onSelect: () => pullBack(message) },
    { label: 'Remove', icon: <Trash size={20} />, danger: true, disabled: busy || !reachable, onSelect: () => control(() => removeQueued(chat.id, message.id)) },
  ]

  const replyBody = (item) => (paired
    ? <MarkdownBody text={item.text} className="cv-agent pv" messageId={item.id} />
    : <RichReply item={item} chat={chat} className="cv-agent pv" />)

  const openArtifact = (card) => {
    setCanvasArtifact(card)
    setCanvasOpen(true)
  }

  const drawRailItem = (item) => {
    if (item.kind === 'work') {
      return <WorkCluster key={item.id} items={item.items} active={activity?.workId === item.id} atWork={atWork.has(item.id)} chat={chat} />
    }
    if (item.kind === 'shown') return <ShownCards key={item.id} cards={item.cards} chat={chat} onArtifact={paired ? null : openArtifact} />
    if (item.kind === 'reasoning' || item.kind === 'reasoning-stream') {
      // A turn can report usage for more than one thought block.
      // Show its reported total only on the current live row.
      return (
        <ReasoningBlock key={item.id} item={item} live={activity?.reasoningId === item.id}
          tokens={item.turn != null ? chat.thinkingTurns?.[item.turn] : null} />
      )
    }
    if (item.kind === 'stream') {
      // The live reply - markdown as it arrives, with a breathing
      // caret riding the end. The settled message.added replaces
      // this item whole, so a beat the throttle holds back never
      // loses text: the settle carries the complete reply.
      return (
        <Reply key={item.id}>
          <MarkdownBody
            text={item.text}
            live
            className="cv-agent pv"
            tail='<span class="cv-caret" aria-hidden="true"></span>'
            pictures={!paired}
          />
        </Reply>
      )
    }
    if (item.kind === 'message') {
      if (item.role === 'user') {
        // Another agent's word (a lead's brief, a worker's report)
        // says whose it is; the chat's first such message, when this
        // chat is a worker, says who started it. Its words are
        // markdown, like any agent's.
        if (item.origin) {
          const started = !item.origin.report && item.id === firstBrief
          return (
            <div key={item.id} className="cv-user cv-user--agent" data-search-message={item.id} tabIndex={-1}>
              <OriginChip origin={item.origin} chatId={chat.id} started={started} />
              {item.text && <MarkdownBody text={item.text} className="cv-agent cv-origin-body pv" />}
              <ChatImages images={item.images} chat={chat} label="Picture from another agent" />
            </div>
          )
        }
        // The words, then the pictures sent with them, plus the way to edit them.
        const rewindCheck = !paired ? canRewindMessage(chat, item, { thisDevice, allowRemote: reachable }) : null
        const userActions = !paired && !chat.shared && item.id ? (
          <div className="cv-user-actions">
            <button
              type="button"
              className="cv-user-action"
              disabled={!rewindCheck?.allowed || rewindingId === item.id}
              title={rewindCheck?.allowed ? 'Opens a new chat with everything before this message, and this message ready to edit. This chat stays as it is.' : rewindCheck?.reason}
              onClick={() => editInNewChat(item)}
            >
              <PencilSimple size={16} aria-hidden="true" />
              <span>{rewindingId === item.id ? 'Opening…' : 'Edit in a new chat'}</span>
            </button>
          </div>
        ) : null
        if (item.images?.length) {
          return (
            <div key={item.id} className="cv-user" data-search-message={item.id} tabIndex={-1}>
              <SaidBy by={item.by} />
              {item.text && <div className="pv" dir="auto">{item.text}</div>}
              <ChatImages images={item.images} chat={chat} label="Attached picture" />
              {userActions}
            </div>
          )
        }
        return (
          <div key={item.id} className="cv-user" data-search-message={item.id} tabIndex={-1}>
            <SaidBy by={item.by} />
            <div className="pv" dir="auto">{item.text}</div>
            {userActions}
          </div>
        )
      }
      // A turn that was interrupted or failed: the word, then the reason.
      if (item.role === 'note' && item.turnEnd) {
        return (
          <p key={item.id} className="cv-node cv-note cv-turn-end" data-outcome={item.turnEnd}>
            <span className="cv-turn-end-word">{item.label}</span>
            {item.reason && <span className="pv">: {item.reason}</span>}
          </p>
        )
      }
      if (item.role === 'note') {
        if (item.text === 'This session was compacted before this message.' || item.text === 'This session was compacted.') {
          const rule = (
            <svg aria-hidden="true" width="0" height="1">
              <line x2="100%" y1=".5" y2=".5" stroke="currentColor" />
            </svg>
          )
          return (
            <div key={item.id} className="cv-node cv-note cv-compacted" role="separator" aria-label={item.text}>
              {rule}Compacted{rule}
            </div>
          )
        }
        return <p key={item.id} className="cv-node cv-note pv" dir="auto">{item.text}</p>
      }
      // Peer-Bot handoff messages (`bot-answer:` prefix or speaker metadata)
      // carry an explicit Bot attribution badge so group handoffs stay readable.
      const rawText = typeof item.text === 'string' ? item.text : ''
      const peerMatch = rawText.match(/^bot-answer:\s*(?:\[([^\]]+)\]|@([a-z0-9_-]+))?:?\s*([\s\S]*)$/i)
      const speakerId = item.speakerBot ?? item.speaker_bot_id ?? item.handoff_bot_id ?? item.botName ?? null
      if (peerMatch || speakerId) {
        const rawSpeaker = speakerId || peerMatch?.[1] || peerMatch?.[2] || 'Peer Bot'
        const matchedBot = botsList.find(
          (b) => b.config.id === rawSpeaker || b.config.handle === rawSpeaker,
        )
        const speakerLabel = matchedBot
          ? `${matchedBot.config.name} (@${matchedBot.config.handle})`
          : String(rawSpeaker)
        const handoffBody = peerMatch ? peerMatch[3].trim() || rawText : rawText
        return (
          <div key={item.id} className="cv-node bs-peer-handoff" data-search-message={item.id} tabIndex={-1}>
            <div className="bs-peer-handoff-head">
              <Robot size={13} aria-hidden="true" />
              <span className="pv">{speakerLabel}</span>
            </div>
            <MarkdownBody text={handoffBody} className="cv-agent pv" />
            <CopyReply text={handoffBody} />
          </div>
        )
      }
      // Agent messages are markdown - the harness's own output
      // shape - rendered through the escape-first mini renderer,
      // parsed once per message (MarkdownBody's cache). A dev
      // server it names gets its "Open beside chat" button.
      const servers = hasSites ? devServersIn(item.text) : []
      if (servers.length) {
        return (
          <Reply key={item.id} text={item.text}>
            {replyBody(item)}
            <SiteButtons servers={servers} chatId={chat.id} {...siteOf} />
          </Reply>
        )
      }
      return (
        <Reply key={item.id} text={item.text}>
          {replyBody(item)}
        </Reply>
      )
    }
    const question = chatQuestion(item)
    if (question) return <QuestionCard key={item.id} by={<SaidBy by={item.answeredBy} />} item={item} model={question} onAnswer={answerDecision} busy={busy} reachable={reachable} />
    // The matching tool run already tells the story of a settled approval, but
    // not that a teammate gave it.
    if (!item.pending && !item.answeredBy && item.toolName && toolCalls.has(`${item.toolName}|${JSON.stringify(item.input)}`)) return null
    return (
      <section key={item.id} className={`cv-node cv-input-panel${item.pending ? ' is-pending' : ''}`} data-search-message={item.id} tabIndex={-1}>
        <div className="cv-tool-line">
          {item.pending && <span className="cv-tool-state" role="status">Needs approval</span>}
          <span className="cv-tool-name" title={isTeamTool(item.toolName) || isBrowserTool(item.toolName) ? item.toolName : undefined}>
            {isTeamTool(item.toolName)
              ? teamTool(item.toolName, item.input, { ask: true, sessions, chatId: chat.id }).label
              : isBrowserTool(item.toolName) ? browserTool(item.toolName, item.input).label
                : machineAsk(item)?.title ?? toolTitle(item.toolName) ?? 'Decision'}
          </span>
          {!item.pending && <span className="cv-tool-state">{item.state === 'retired' ? 'Unanswered' : `Answered: ${decisionAnswer(item)}`}</span>}
          <SaidBy by={item.answeredBy} />
        </div>
        <MotionFold open={item.pending}>
          <DecisionCard item={item} onAnswer={answer} chatId={chat.id} sessions={sessions} busy={busy} reachable={reachable} />
        </MotionFold>
      </section>
    )
  }

  if (popoutActionsRef) {
    popoutActionsRef.current = {
      gitPlace,
      toggleCanvas: !paired ? () => setCanvasOpen((open) => !open) : null,
    }
  }

  // One line in the box says what went wrong, whatever it was.
  // Only what the App reported. A phone shows it in the header, not under the box.
  const contextUse = !shared && (usage || chat.context != null || chat.harness === 'claude') ? {
    used: chat.context?.used ?? null, window: chat.context?.window ?? null, added,
    app: harnessText, summarized: chat.context?.summarized === true,
    onSummarize: canSummarize ? summarizeChat : null, wait: summarizeWait,
    usage, onAutoCompact: setAutoCompact,
  } : null
  const problem = error ? error.text ?? plainWords(error)
    : runError ? plainWords(runError)
      : bound ?? (connection.state === 'error' && connection.error ? plainWords(connection.error) : null)

  return (
    <div ref={viewRef} className={`chatview${teamBeside ? ' has-workers' : ''}`}>
      <ComponentBoundary key={chat.id + ":header"} label="Chat header">
        <ChatHeader
          chat={chat}
          app={harnessText}
          device={elsewhere ? where : null}
          gitPlace={gitPlace}
          account={accountName}
          access={access}
          web={web}
          paired={paired}
          cloudReady={cloudReady}
          onNote={showNote}
          error={headerError}
          onRename={onRename}
          onRetitle={onRetitle}
          onNewTitle={titleWriter(chat, { capabilities, lastCapabilities: () => appCaps, thisDevice })
            ? () => headerControl(() => regenerateTitle(chat.id)) : null}
          tools={<>
            {teamChip}
            {chat.workspace && !paired && <ChangesButton chat={chat} open={changesOpen} onToggle={() => showChanges(!changesOpen)} />}
            {chat.workspace && !paired && <FilesButton open={filesOpen} onToggle={() => showFiles(!filesOpen)} />}
            {chat.workspace && !paired && !phone && <TerminalButton open={terminalOpen} onToggle={() => showTerminal(!terminalOpen)} />}
          </>}
          toolsSlot={toolsSlot}
          stacked={phone}
          onTerminal={phone && chat.workspace && !paired ? () => showTerminal(true) : null}
          context={phone ? contextUse : null}
          onContext={() => setSlashDialog('context')}
          onDetails={() => setSlashDialog('status')}
          onRefresh={handleRefresh}
          canRefresh={canRefresh}
          refreshing={refreshing}
          onCopy={() => headerControl(copyConversation)}
          onCopyClean={() => headerControl(() => copyConversation({ conversationOnly: true }))}
          onAccount={!paired ? () => setManagingHarnesses(chat.harness) : null}
          accountDisconnected={boundAccount?.status === 'disconnected'}
          onControl={headerControl}
          onMakeMachine={() => headerControl(() => setDeviceKind(chat.executor, 'machine'))}
          onRevert={canRevert ? () => setRevertModal({ turn: null }) : null}
          onPopOut={!popoutHeader && !bot ? onPopOut : null}
          ofBot={Boolean(bot)}
          noticesOnly={popoutHeader || Boolean(bot)}
        />
      </ComponentBoundary>
      {bot && (carryOnReady || botBarNote) && (
        <div className="bs-chat-bot-bar" role="region" aria-label="Bot chat controls">
          <div className="bs-chat-bot-ident">
            {botBarNote && <span className="bs-muted pv" role="status">{botBarNote}</span>}
          </div>
          {carryOnReady && (
            <button type="button" className="bs-btn bs-btn--primary bs-btn--sm"
              disabled={carryOnBusy || !reachable} onClick={handleCarryOn}>
              <Play size={12} aria-hidden="true" />
              {carryOnBusy ? 'Resuming...' : 'Carry on'}
            </button>
          )}
        </div>
      )}
      {!bot && !paired && (activeBotId || canvasOpen || sessionApprovals.length > 0 || carryOnReady) && (
        <div className="bs-chat-bot-bar" role="region" aria-label="Bot chat controls">
          <div className="bs-chat-bot-ident">
            {activeBotId && (
              <span className="bs-badge bs-badge--accent">
                <Robot size={12} aria-hidden="true" />
                <span className="pv">{activeBotLabel}</span>
              </span>
            )}
            {botBarNote && (
              <span className="bs-muted pv" role="status">
                {botBarNote}
              </span>
            )}
          </div>
          <div className="bs-chat-bot-controls">
            {carryOnReady && (
              <button
                type="button"
                className="bs-btn bs-btn--primary bs-btn--sm"
                disabled={carryOnBusy || !reachable}
                onClick={handleCarryOn}
              >
                <Play size={12} aria-hidden="true" />
                {carryOnBusy ? 'Resuming...' : 'Carry on'}
              </button>
            )}
            {activeBotId && botsList.length > 0 && (
              <>
                <button
                  type="button"
                  className="bs-btn bs-btn--sm"
                  data-picker="move-to-bot"
                  aria-haspopup="listbox"
                  aria-expanded={picker?.kind === 'move-to-bot'}
                  disabled={movingBot || !reachable || turnOpen || chat.running}
                  title={turnOpen || chat.running ? 'Cannot move while streaming' : 'Move this chat to another Bot'}
                  onClick={(e) =>
                    setPicker(
                      picker?.kind === 'move-to-bot'
                        ? null
                        : { kind: 'move-to-bot', opener: e.currentTarget },
                    )
                  }
                >
                  <ArrowsLeftRight size={12} aria-hidden="true" />
                  Move to Bot
                  <CaretDown size={11} aria-hidden="true" />
                </button>
                {picker?.kind === 'move-to-bot' && (
                  <PickerMenu
                    label="Move to Bot"
                    portal
                    hideSearch={botsList.length < 6}
                    items={botsList.map((b) => ({
                      id: b.config.id,
                      name: `${b.config.name} (@${b.config.handle})`,
                      disabled: b.config.id === activeBotId,
                    }))}
                    groups={null}
                    selectedId={activeBotId}
                    opener={picker.opener}
                    note="Chat-bound routines move with this conversation; proactive checks stay on the original Bot."
                    onChoose={handleMoveToBot}
                    onClose={() => setPicker(null)}
                  />
                )}
              </>
            )}
            <button
              type="button"
              className={`bs-btn bs-btn--sm${canvasOpen ? ' is-on' : ''}`}
              aria-pressed={canvasOpen}
              onClick={() => setCanvasOpen((open) => !open)}
            >
              <SidebarSimple size={12} aria-hidden="true" />
              Canvas
            </button>
          </div>
        </div>
      )}
      <div className="cv-body">
        <div className="cv-main">
          {/* The workers this chat's agent started: each one's state, a way
              into it, Stop. Only for a chat that has workers. */}
          <ComponentBoundary key={chat.id + ":team"} label="Team status">
            <div className={phone ? undefined : 'cv-team-corner'}>
              <TeamBar chat={chat} canAct={reachable} floating={!phone} shown={teamShown} over={!teamDocks}
                onHide={({ refocus }) => {
                  showTeam(false)
                  // The button is drawn again once the island is gone.
                  if (refocus) requestAnimationFrame(() => teamChipRef.current?.focus({ preventScroll: true }))
                }}
                onReveal={() => (teamDocks ? setTeamWanted(true) : setTeamOver(true))} />
            </div>
          </ComponentBoundary>
          <div className="cv-scroll" ref={scrollRef} onScroll={(event) => {
            const el = event.currentTarget
            const from = scrolledTo.current
            scrolledTo.current = el.scrollTop
            followLatest.current = stillFollows(el, followLatest.current, from)
            // Text that came in during a jump is followed too; a reader who
            // scrolls off meanwhile is left alone.
            if (el.scrollTop < from) jumpingTo.current = null
            else if (jumpingTo.current != null && el.scrollTop >= jumpingTo.current - 2) settleAtLatest(el)
          }}>
            <div className="cv-thread" ref={threadRef} onClick={siteOf ? followsSites({ ...siteOf, chatId: chat.id }) : undefined} data-press={messagePress ? '' : undefined} {...messagePress}>
              {rail.length === 0 && !bot && !toChat.length && !activity?.label && !(chat.unstarted && chat.status === 'failed')
                && <p className={`cv-node cv-note${loadsMessages ? ' cv-loading' : ''}`}>
                  {loadsMessages ? 'Loading messages...' : 'The transcript will appear here.'}
                </p>}
              {quiet.map(renderRailItem)}
              {toChat.map((message) => (
                <div key={message.id} className="cv-user" role="status" aria-label="Sending">
                  {(message.said ?? message.text) && <div className="pv" dir="auto">{message.said ?? message.text}</div>}
                  {message.pictures > 0 && <HeldPictures items={message.items} />}
                </div>
              ))}
              {activity?.label && <ComponentBoundary key={activity.waitKey} label="Activity indicator" fallback={null}>
                {activity.later ? <LaterWait label={activity.label} /> : <ChatWait label={activity.label} />}
              </ComponentBoundary>}
            </div>
          </div>

          <ComponentBoundary key={chat.id + ":composer"} label="Composer">
          <div className="cv-composer">
        <LatestButton key={chat.id} scrollRef={scrollRef} threadRef={threadRef} following={followLatest}
          newest={newestWords(rail)} onJump={goToLatest} />
        {/* On the phone the browser never opens by itself: the chat says
            the agent is in it, and a tap opens the browser. */}
        {isMobile && !shared && isBrowsing(chat) && (
          <button type="button" className="cv-browsing" onClick={() => requestBrowser({ chatId: chat.id })}>
            <span className="cv-browsing-dot" />
            {harnessLabel(chat.harness)} is browsing
            <Globe size={13} />
          </button>
        )}
        {!paired && sessionApprovals.length > 0 && (
          <div className="bs-chat-approvals">
            {sessionApprovals.map((approval) => (
              <ApprovalCard
                key={approval.id}
                approval={approval}
                api={chatApi}
                botName={activeBotLabel || ''}
                disabled={!reachable}
                onDecided={handleSemanticApprovalDecided}
              />
            ))}
          </div>
        )}
        {bot?.cards}
        {!paired && conversationGrants.length > 0 && (
          <ConversationAllowancesBar
            grants={conversationGrants}
            api={chatApi}
            sessionId={chat.id}
            disabled={!reachable}
            onRevoked={(grantId) =>
              setConversationGrants((current) => current.filter((g) => g.id !== grantId))
            }
          />
        )}
        {bot?.deleted && <p className="bp-deleted" role="note">This bot was deleted. You can still read what it wrote.</p>}
        <ComponentBoundary label="Running tasks" fallback={null}>
          <TaskStrip api={chatApi} chatId={chat.id} status={chat.status} working={turnOpen} prompt={lastPrompt} canAct={reachable} />
        </ComponentBoundary>
        {leaves && <MovedLine chat={chat} move={move} reachable={reachable} />}
        <div className="cv-box" hidden={bot?.deleted || leaves || undefined} ref={composerBoxRef}
          onClick={focusComposerSpace} onDragOver={attachInput.onDragOver} onDrop={attachInput.onDrop}>
          {menus.element}
          <QuestionNotice question={openQuestion} attached={attached.length > 0} canDismiss={canDeliver}
            onDismiss={() => send('dismiss')} />
          <BoxNotice open={Boolean(archived?.has(chat.id))} kind="note"
            actions={<button type="button" className="cv-notice-act" onClick={() => setChatArchived(chat.id, false)}>Unarchive</button>}>
            This chat is archived.
          </BoxNotice>
          {!shared && <LimitNotice chat={chat} api={chatApi?.ready ? chatApi : null} appName={harnessText}
            canSwitch={!bot && !activeBotId} onGoOn={goOnAfterLimit} onProblem={setError} />}
          <ProblemNotice text={problem} />
          <HeldMessages messages={held} canRetry={canDispatch && delivery.send != null} canEdit={!hasDraft && canCompose}
            onRetry={sendAgain} onEdit={editHeld} onRemove={({ id }) => outbox.drop(composerKey, id)} />
          <HeldMessages messages={waiting.map((row, i) => ({ ...row, text: row.words,
            state: row.why ? 'failed' : !reachable ? 'waiting' : shownIn(row, { timeline: chat.timeline, queue }) ? 'arrived' : i === 0 ? 'sending' : 'waiting',
            waitingWords: reachable ? 'Goes after the message above.'
              : row.tried && away ? `This may have arrived already. RMA checks when ${access === 'offline' ? blockedDevice : 'this device'} is back.` : null }))}
            sendingWords="Sending"
            waitingWords={access === 'gone' ? `${blockedDevice} left your Cloud, so this cannot be sent.`
              : access === 'offline' ? `Will be sent when ${blockedDevice} is back and RMA is open.`
                : 'Will be sent when this device is back online.'}
            canRetry={canDispatch} canEdit={!hasDraft && canCompose}
            onRetry={({ id }) => waitingMessages.note(id, { why: null, again: false })} onEdit={editHeld}
            onRemove={({ id }) => waitingMessages.drop(id)} />
          {/* What stops the next message, in the box it stops. It sits above the
              field, so the field stays level with the panes beside it. */}
          {accountNotice && !error && (
            <div className="cv-notice" role="status">
              <span className="cv-notice-text">
                {accountNotice.before}{accountNotice.name && <span className="pv">{accountNotice.name}</span>}{accountNotice.after}
              </span>
              <span className="cv-notice-actions">
                {accountNotice.action === 'reconnect' ? (
                  <button type="button" className="cv-notice-act" onClick={() => setReconnecting(chatAccount.account)}>Reconnect</button>
                ) : (
                  <button type="button" className="cv-notice-act" onClick={() => (bot ? bot.onStartFresh() : requestApp('new-chat', { chatId: chat.id }))}>{bot ? 'Start fresh' : 'Start a new chat'}</button>
                )}
              </span>
            </div>
          )}
          {!accountNotice && (sourceGone || overLimit) && !error && (
            <div className="cv-notice" role="status">
              <span className="cv-notice-text">{sourceGone || 'This ChatGPT plan has reached its limit.'}</span>
              <span className="cv-notice-actions">
                {!sourceGone && <ChatGPTUsageLink className="cv-notice-act" />}
                {sourceGone && repair && !turnOpen && (
                  <button
                    type="button"
                    className="cv-notice-act"
                    aria-disabled={retrying || undefined}
                    onClick={() => repair === 'retry' ? retrySource() : openModels(chatSource.id)}
                  >
                    {retrying ? 'Trying…' : actionWords(repair, chatSource)}
                  </button>
                )}
                {canChange.model && !turnOpen && (
                  <button type="button" className="cv-notice-act" onClick={() => openModelPicker({ reveal: true })()}>Change model</button>
                )}
              </span>
            </div>
          )}
          {queue.length + toQueue.length > 0 && (
            <div className="cv-queue">
              <div className="cv-queue-head">
                {chat.queuePaused ? (
                  <>
                    <span>Queue paused</span>
                    <button
                      type="button"
                      className="cv-queue-resume"
                      disabled={!reachable}
                      onClick={() => control(() => resumeQueue(chat.id))}
                    >
                      Resume queue
                    </button>
                  </>
                ) : (
                  <span>{queue.length + toQueue.length} queued</span>
                )}
              </div>
              {queue.map((message) => (
                <div key={message.id} className="cv-queue-row">
                  <span className="cv-queue-text pv" dir="auto">{message.text}</span>
                  <SaidBy by={message.by} className="cv-queue-by" />
                  {message.images?.length > 0 && (
                    <span
                      className="cv-queue-pics"
                      title={`${message.images.length} picture${message.images.length > 1 ? 's' : ''} with it`}
                    >
                      <ImageSquare size={13} />
                      {message.images.length}
                    </span>
                  )}
                  <span className="cv-queue-actions">
                    {!phone && <><button
                      type="button"
                      className="cv-queue-icon"
                      title="Edit - back to the composer"
                      aria-label="Edit queued message"
                      disabled={busy || !reachable}
                      onClick={() => pullBack(message)}
                    >
                      <PencilSimple size={16} />
                    </button>
                    <button
                      type="button"
                      className="cv-queue-icon"
                      title="Remove"
                      aria-label="Remove queued message"
                      disabled={busy || !reachable}
                      onClick={() => control(() => removeQueued(chat.id, message.id))}
                    >
                      <X size={16} />
                    </button></>}
                    <button
                      type="button"
                      className="cv-queue-steer"
                      title={blockingQuestion ? 'This message stays queued while the App waits for an answer' : steerLabel}
                      disabled={!reachable || Boolean(blockingQuestion)}
                      onClick={() => control(() => steerQueued(chat.id, message.id))}
                    >
                      {!phone && <ArrowUpRight size={14} weight="bold" />}
                      {phone && turnOpen && INTERRUPT_STEER.has(chat.harness) ? 'Send now' : steerButton}
                    </button>
                    {phone && (
                      <button type="button" className="cv-queue-icon" aria-label="More for this queued message" aria-haspopup="menu"
                        onClick={(e) => setQueuedMenu({ id: message.id, anchor: e.currentTarget })}>
                        <DotsThree size={22} weight="bold" />
                      </button>
                    )}
                  </span>
                </div>
              ))}
              {toQueue.map((message) => (
                <div key={message.id} className="cv-queue-row">
                  <span className="cv-queue-text pv" dir="auto">{(message.said ?? message.text) || 'Attachment'}</span>
                </div>
              ))}
            </div>
          )}
          {queuedMenu && queue.some(({ id }) => id === queuedMenu.id) && (
            <ContextMenu anchor={queuedMenu.anchor} label="Queued message" onClose={() => setQueuedMenu(null)}
              items={queuedItems(queue.find(({ id }) => id === queuedMenu.id))} />
          )}
          {pressed && <ContextMenu x={0} y={0} label="Message" items={pressedItems()} onClose={() => setPressed(null)} />}
          <AttachmentChips composerKey={composerKey} takesImages={takesImages} app={harnessText ?? 'This app'} />
          <div className={shared ? 'cv-foot is-bare' : `cv-foot${compactControls ? ' is-compact-composer' : ' is-full'}${phone ? ' is-stacked' : tallMessage ? ' is-tall' : ''}`}>
            {!shared && <ComposerStart menus={menus} disabled={!canCompose || !reachable}>{attachInput.button}</ComposerStart>}
            <textarea
              {...menus.fieldProps}
              ref={inputRef}
              aria-label="Message"
              dir="auto"
              rows={1}
              title={blocked ?? undefined}
              value={text}
              onFocus={() => {
                claimText()
                claimPictures()
              }}
              onPaste={attachInput.onPaste}
              onChange={(e) => {
                setText(e.target.value)
                wakeEarly()
                menus.track(e)
              }}
              onKeyUp={menus.track}
              onClick={menus.track}
              onBlur={menus.dismiss}
              onKeyDown={(e) => {
                // The / and @ menus take their keys first.
                if (menus.onKeyDown(e)) return
                const offered = suggestion && suggestionKey(e.nativeEvent)
                if (offered) {
                  e.preventDefault()
                  e.stopPropagation()
                  if (offered === 'use') takeSuggestion()
                  else setDismissedSuggestion(suggestion.id)
                  return
                }
                // A phone's keyboard Enter is a new line; the send button sends.
                // The keyboard catalog handles Ctrl/Cmd+Enter to queue.
                if (e.key === 'Enter' && !e.shiftKey && !e.ctrlKey && !e.metaKey && !e.altKey && !phone && !e.nativeEvent.isComposing) {
                  e.preventDefault()
                  send()
                }
                // Up on an empty composer brings the last queued message back.
                if (e.key === 'ArrowUp' && !text && queue.length > 0 && !phone) {
                  e.preventDefault()
                  pullBack(queue[queue.length - 1])
                }
              }}
              placeholder={
                bot?.deleted ? '' : suggestion ? suggestion.text : blocked ??
                (canCompose
                  ? bot && !pendingDecision && !turnOpen ? `Message ${bot.name}` : delivery.send === 'answer'
                    ? 'Type an answer' : delivery.send == null ? 'Choose an answer above'
                    : pendingDecision
                    ? 'Decide above - or send a message'
                    : turnOpen
                      ? changesApp ? `Send a message to ${runAppText}` : 'Send a follow-up'
                      : 'Send a message'
                  : 'This chat never started. Start a new chat to try again.')
              }
              aria-describedby={suggestion && !phone ? `suggestion-${chat.id}` : undefined}
              disabled={!canCompose || !(reachable || canHold)}
              spellCheck={false}
            />
            {suggestion && (
              <button type="button" className="cv-suggest" onClick={takeSuggestion} aria-label={`Use the suggestion: ${suggestion.text}`}>Use</button>
            )}
            {/* The App, the model with its effort and the permission are always
                in sight. A folded box shows the App and the permission as
                their marks. */}
            {!shared && <div className="nc-pickers" ref={pickersRef}>
              <button
                type="button"
                className="nc-meta nc-run-app"
                onClick={togglePicker('harness')}
                aria-haspopup="listbox"
                aria-expanded={picker?.kind === 'harness'}
                data-picker="harness"
                aria-label={nextAccountName ? `App: ${runAppText}, account: ${nextAccountName}` : `App: ${runAppText}`}
                title={changesApp ? `Your next message goes to ${runAppText}` : 'Switch App in this chat'}
              >
                <HarnessMark harness={runApp} size={16} />
                {!compactControls && <span className="nc-app-name">{runAppText}</span>}
                {nextAccountName && <span className="cv-next-account pv">{nextAccountName}</span>}
                {compactControls && <CaretDown className="nc-picker-caret" size={11} aria-hidden="true" />}
              </button>
              {picker?.kind === 'harness' && <PickerMenu label="App" portal place="above" searchPlaceholder="Search apps"
                items={!appsOnExecutor && !appError ? [{ id: '__loading__', name: 'Loading Apps…', disabled: true }] : availableApps.map(app => ({ id: app.id, name: harnessLabel(app), tag: appTag(app.id), disabled: app.id !== runApp && !appSwitch.allowed,
                  room: roomOf(app.id, app.id === runApp ? (changesApp ? nextAccountId : chat.appAccountId) ?? null : null) }))}
                renderTrailing={renderRoom}
                groups={null} selectedId={runApp} leaving={pickerLeaving} onClose={leaveApps} opener={picker.opener}
                note={picker.checking ? `Checking ${harnessLabel(picker.checking, availableApps)} accounts…` : appError ?? (appsOnExecutor ? appSwitch.note : null)}
                renderIcon={app => <HarnessMark harness={app.id} size={16} />}
                onChoose={id => {
                  if (pickerLeaving) return
                  if (picker.checking) return
                  if (id === runApp && !(changesApp && appSwitch.allowed)) { hidePicker(); return }
                  if (!appSwitch.allowed || !availableApps.some(app => app.id === id)) return
                  void chooseApp(id)
                }}
                footer={appError ? <button type="button" onClick={() => setAppAttempt(n => n + 1)}>Retry</button>
                  : !paired && reachable ? <button type="button" onClick={() => { hidePicker(); setManagingHarnesses(runApp ?? true) }}>Manage apps…</button> : null}
              />}
              {picker?.kind === 'app-account' && <PickerMenu label={`${harnessLabel(picker.app, availableApps)} account`} portal place="above" hideSearch
                items={picker.choice.items.map((item) => ({ ...item, room: roomOf(picker.app, pickedAccountId(item.id)) }))} renderTrailing={renderRoom}
                selectedId={picker.rechosen ? picker.choice.selected.id : null} leaving={pickerLeaving} onClose={hidePicker} opener={picker.opener}
                note={`Choose which ${harnessLabel(picker.app, availableApps)} sign-in this chat goes on with.`}
                onChoose={id => { if (!pickerLeaving) chooseAppAccount(id) }}
              />}
              <ModelButton
                model={runModel ?? 'Default model'}
                unset={!runPick.model}
                tiers={effortChoice?.tiers}
                effort={chat.effort}
                fast={!changesApp && Boolean(chat.fast) && harness?.fast_supported === true}
                open={picker?.kind === 'model'}
                title={hintModel(runSource ? `Model from ${runSource.name}` : 'Model - applies to the next turn')}
                onClick={openModelPicker()}
              />
              {picker?.kind === 'model' && (
                <ModelPicker
                  app={runApp}
                  appName={runAppText}
                  appModels={ownModelRows(runModels, runApp)}
                  connections={runConnections}
                  sharing={sharing}
                  selected={{ model: runPick.model, source: runPick.endpointId }}
                  inChat
                  revealYours={picker.reveal}
                  canConnect={!web && !elsewhere}
                  emptyLine={`Add models on ${where}`}
                  note={runBorrowed ? BORROWED_MODELS : null}
                  onPick={pickModel}
                  onConnect={() => openModels()}
                  onSignIn={() => { hidePicker(); setManagingHarnesses('codex') }}
                  effort={effortChoice}
                  fast={fastChoice}
                  startAt={picker.part}
                  {...composerMenu}
                />
              )}
            </div>}
            <div className="nc-send-group">
              {!shared && !changesApp && showsPermission && (
                <button
                  type="button"
                  className="nc-meta nc-meta--picker"
                  data-unset={!chat.permissionMode || undefined}
                  disabled={!canPickPermission}
                  onClick={togglePicker('permission')}
                  aria-haspopup="listbox"
                  aria-expanded={picker?.kind === 'permission'}
                  aria-label={`${permissionTitle}: ${permissionLabel}`}
                  data-picker="permission"
                  title={hintPermission(`${permissionTitle} for the next prompt`)}
                >
                  <span className="nc-picker-value">
                    <PermissionIcon mode={resolvedPermission ?? permissionValue ?? (permissionNote ? null : defaultPermission)} />
                    <span className="nc-control-label">{{ 'Bypass permissions': 'Bypass', 'Accept edits': 'Edits' }[permissionLabel] ?? permissionLabel}</span>
                  </span>
                </button>
              )}
              {/* The buttons plugins add to the composer (dictation's
                  microphone, say), dimmed while the chat can't take text. A
                  project's plugin shows only in its project's chats. */}
              {!shared && allowsIntegrations(appsOnExecutor) && (
                <ComponentBoundary label="Plugin controls" fallback={null}>
                  <PluginComposerButtons
                    inputRef={inputRef}
                    setText={setText}
                    composer={chat.id}
                    workspace={chat.workspace ?? null}
                    actions={attachInput.pluginActions}
                    disabled={!canCompose || !reachable}
                  />
                </ComponentBoundary>
              )}
              {picker?.kind === 'permission' && (
                <PickerMenu
                  label={permissionTitle}
                  portal
                  wide
                  align="right"
                  hideSearch
                  items={permissionItems.map((item) => ({
                    ...item,
                    disabled: !canPickPermission,
                  }))}
                  groups={null}
                  selectedId={resolvedPermission ?? defaultPermission ?? ''}
                  onChoose={changePermission}
                  note="Applies to the next prompt. A reply already in progress keeps its permission, but Bypass permissions stops it from asking."
                  {...composerMenu}
                  renderIcon={permissionPickerIcon}
                  renderSubline={(item) =>
                    (item.checked == null ? item.id : item.canonical) === defaultPermission ? (
                      <span className="nc-item-sub">
                        {harnessText} runs this by default
                      </span>
                    ) : null
                  }
                />
              )}
              <ChatSendActions
                runAction={runAction}
                showSend={showSend}
                canSend={canSend || canWait}
                sendLabel={canHold ? 'Send when it is back' : delivery.send === 'steer' ? steerLabel : delivery.send === 'answer' ? 'Send answer' : 'Send message'}
                sendHint={bound || (canHold ? `Goes when ${access === 'offline' ? blockedDevice : 'this device'} is back` : delivery.send === 'answer' ? 'Answer the question'
                  : delivery.send === 'steer' ? `${steerLabel} (Enter) - ${hintQueue('Queue')}` : 'Send')}
                onSend={() => send()}
                onInterrupt={interruptReply}
              />
            </div>
          </div>
        </div>
        {/* Only what the App reported: a limit it never named is not guessed.
            The line keeps its height without it, so the box never moves. */}
        <div className="cv-under">
          {suggestion && !(slashNote && !error) && <p className="cv-under-note cv-suggest-keys" id={`suggestion-${chat.id}`}>Tab to use, Esc to dismiss</p>}
          {slashNote && !error && <p className="cv-under-note" role="status" title={slashNote}>{slashNote}</p>}
          {contextUse && !phone && (
            <ComponentBoundary label="Context usage" fallback={null}>
              <ContextRing {...contextUse} />
            </ComponentBoundary>
          )}
        </div>
        {slashDialog === 'context' && phone && contextUse && <ContextSheet {...contextUse} onClose={() => setSlashDialog(null)} />}
        {slashDialog === 'help' && <HelpModal app={harnessText} own={ownCommands({ inChat: true, cloud: cloudReady })} commands={menus.commands} onClose={() => setSlashDialog(null)} />}
        {slashDialog === 'status' && <StatusModal chat={chat} app={harnessText}
          device={where} modelLabel={chatSource ? `${modelName(chat.model)} from ${chatSource.name}` : modelName(chat.model)}
          added={added} permissionLabel={permissionValue ? permissionModeLabel(permissionWords, permissionValue) : null}
          onClose={() => setSlashDialog(null)} />}
        {managingHarnesses && !paired && createPortal(
          <HarnessManagerModal
            web={web}
            initialDeviceId={elsewhere ? chat.executor : null}
            initialHarnessId={typeof managingHarnesses === 'string' ? managingHarnesses : null}
            onClose={closeApps}
          />, document.body
        )}
        {reconnecting && !paired && createPortal(
          <SignInModal
            web={web}
            harnessId={chat.harness}
            app={harness}
            deviceId={chatExecutor}
            machineName={elsewhere ? where : null}
            accountId={reconnecting.id}
            accountLabel={reconnecting.label}
            authKind={reconnecting.auth_kind}
            identityKnown={reconnecting.identity_known}
            signInMethods={harness?.sign_in_methods}
            onDone={() => {
              setReconnecting(null)
              accountState.refresh()
            }}
          />, document.body
        )}
        {connecting && !connecting.at && !paired && createPortal(
          <AddModels web={web} onAdded={offerAdded} onClose={() => setConnecting(null)} />, document.body
        )}
        {connecting?.at && !paired && createPortal(
          <HarnessManagerModal
            web={web}
            initialDeviceId={chatExecutor}
            initialHarnessId={chat.harness}
            initialTab="models"
            initialConnection={connecting.at}
            onClose={() => {
              setConnecting(null)
              refreshConnections(chatExecutor).catch(() => {})
            }}
          />, document.body
        )}
        {revertModal && !paired && createPortal(
          <TurnRevertModal
            open
            chat={chat}
            api={apiFor(elsewhere ? chat.executor : null)}
            thisDevice={thisDevice}
            allowRemote={!paired && reachable}
            initialTurn={revertModal.turn}
            onReverted={({ rewound }) => {
              setSlashNote(
                rewound
                  ? 'Reverted workspace files and rewound this chat.'
                  : 'Reverted workspace files to the selected turn.',
              )
            }}
            onClose={() => setRevertModal(null)}
          />,
          document.body,
        )}
          </div>
          </ComponentBoundary>
        </div>
        {!paired && <ChangesModal chat={chat} open={changesOpen} onOpen={showChanges} dock={changesDock} />}
        {!paired && <ChatFiles key={chat.id} chat={chat} open={filesOpen} onOpen={showFiles} dock={changesDock} phone={phone} web={web} />}
        {!paired && <ChatTerminal key={`terminal:${chat.id}`} chat={chat} open={terminalOpen} onOpen={showTerminal} dock={changesDock} wide={!narrowTerminal} phone={phone} web={web} />}
        {!paired && canvasOpen && (
          <ArtifactPanel
            key={canvasArtifact ? `${canvasArtifact.id}@${canvasArtifact.version}` : 'latest'}
            initialArtifactId={canvasArtifact?.id ?? null}
            open={canvasOpen}
            sessionId={chat.id}
            botId={activeBotId}
            onClose={() => {
              setCanvasOpen(false)
              setCanvasArtifact(null)
            }}
            onSendToBot={(note) => {
              setText((draft) => (draft.trim() ? `${draft}\n\n${note}` : note))
              requestAnimationFrame(() => inputRef.current?.focus())
            }}
          />
        )}
      </div>
    </div>
  )
}
