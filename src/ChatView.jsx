import ComponentBoundary, { RenderPart } from './ComponentBoundary.jsx'
import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from 'react'
import MotionFold from './MotionFold.jsx'
import { dockComposer, liftPrompt } from './workspace-motion.js'
import { createPortal } from 'react-dom'
import {
  ArrowUUpLeft,
  ArrowUpRight,
  ArrowsLeftRight,
  Globe,
  ChatCircleText,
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
  Lightning,
} from '@phosphor-icons/react'
import { useConsole } from './state/console.jsx'
import { chatAccess, deviceName, signedIn } from './cloud.js'
import { railItems } from './state/reducer.js'
import { railActivity, reasoningLabel, workRail, workStep } from './quiet-rail.js'
import { elapsedLabel, groupSentence, heldLine, stepLine } from './step-words.js'
import { browserTool, isBrowserTool } from './browser-tools.js'
import { harnessLabel } from './harness-names.js'
import { findModel, modelDisplayName, prettyModelName } from './model-display.js'
import { permissionModeItems, permissionModeLabel, resolvePermissionWord } from './permission-modes.js'
import { HarnessMark } from './brand-marks.jsx'
import HarnessManagerModal from './HarnessManagerModal.jsx'
import { pickable } from './harness-manager.js'
import { appSwitchAvailability } from './app-selection.js'
import { useAppAccounts } from './use-app-accounts.js'
import { CHATGPT_PLAN } from './app-accounts.js'
import { isCommandRun, shellInner } from './command-card.js'
import { renderMarkdown } from './markdown.js'
import { handleCodeCopy } from './md-copy.js'
import './md-copy.css'
import { useLanguage } from './i18n/react.jsx'
import { bodyPreview, MAX_RENDER_LINES, shouldRenderLive } from './render-budget.js'
import { jsonCaption, jsonIsLarge, jsonShape, readJson } from './json-card.js'
import ContextRing from './ContextRing.jsx'
import ChatHeader from './ChatHeader.jsx'
import ChatSendActions from './ChatSendActions.jsx'
import QuestionCard from './QuestionCard.jsx'
import { activeQuestions, chatQuestion } from './chat-question.js'
import { chatSendActions, composerDelivery } from './chat-send.js'
import PickerMenu from './PickerMenu.jsx'
import ComposerOptions from './ComposerOptions.jsx'
import { EffortSlider, EffortLabel, effortLabel } from './EffortPicker.jsx'
import { composerOpener } from './composer-controls.js'
import { usePickerDismissal } from './use-picker-dismissal.js'
import { EndpointManagerModal } from './EndpointManager.jsx'
import { hasTauri, isMobile } from './platform.js'
import { useCompactComposer, usePhoneLayout } from './phone-layout.js'
import { findDevServers } from './devservers.js'
import { isBrowsing, requestBrowser } from './browser-placement.js'
import { usePrivacyMode } from './privacy.js'
import { useHint, useModelSwitches, usePaletteSource, useShortcut } from './keyboard.jsx'
import { useComposerMenus } from './useComposerMenus.jsx'
import { mentionedChats, ownCommands, takeCommands } from './composer-menus.js'
import { ACTION_TARGETS, lastAnswer, refusalFor } from './slash-actions.js'
import { HelpModal, StatusModal } from './SlashDialogs.jsx'
import { requestApp } from './app-requests.js'
import { openPopup } from './popups.js'
import { openChanges } from './ChangesModal.jsx'
import { canCopyChat, chatMarkdown, copiedLine } from './chat-markdown.js'
import { chatRights } from './chat-header.js'
import { claimInserter, advanceComposerDraft } from './composer-insert.js'
import { scopedComposerKey } from './composer-scope.js'
import { useComposerDraft } from './useComposerDraft.js'
import FileChangeCard from './FileChangeCard.jsx'
import { fileChangeCards } from './file-change-card.js'
import { toolTitle } from './decision-text.js'
import { t } from './i18n/index.js'
import { offeredOptions } from './features/attention/roles.js'
import { secretTarget } from './features/attention/secret.js'
import { revealStore } from './features/attention/reveal.js'
import { cardKey, takesText } from './features/attention/keys.js'
import { placeInLine, requestLine } from './features/attention/queue.js'
import { planOf, planTitle } from './features/attention/plan.js'
import { useClickGuard } from './features/attention/use-guard.js'
import './features/attention/attention.css'
import { useReveal } from './features/attention/use-reveal.js'
import { addAttachment, removeAttachment, setFocusedComposer } from './attachments.js'
import { AttachmentChips, useAttachInput, useAttachments } from './ComposerAttachments.jsx'
import { outgoing, outgoingOrThrow, takesNoPictures, takesPictures } from './composer-attachments.js'
import { ChatImages, chatImageDataUrl } from './chat-images.jsx'
import { errorCopy } from './error-copy.js'
import { isTeamTool, teamTool } from './team.js'
import { requestBeside } from './team-placement.js'
import TeamBar from './TeamBar.jsx'
import PluginComposerButtons from './PluginComposerButtons.jsx'
import { allowsIntegrations } from './integration-mode.js'
import TurnRevertModal from './TurnRevertModal.jsx'
import SideChatDrawer from './SideChatDrawer.jsx'
import ApprovalCard, { ConversationAllowancesBar } from './ApprovalCard.jsx'
import ArtifactPanel from './ArtifactPanel.jsx'
import { createBotsClient } from './bots.js'
import { buildRewindSeed, canRewindMessage, forkBeforeMessage } from './turn-revert.js'
import { mergeTakeawayIntoDraft, parseBtwCommand } from './side-chat.js'
import { placeWords, useGitPlaces } from './git-places.js'
import { readCatalog } from './catalog-read.js'
import './chatview.css'
import './composer.css'
import './team.css'

// The harnesses that run one process per prompt cannot take a message
// mid-turn: Steer interrupts the turn and runs the message next there.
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
      <ArrowBendUpLeft className="rtl-flip" size={11} />
      <span className="pv">
        {started ? 'Started by ' : 'from '}
        {origin.title}
      </span>
    </button>
  )
}

/// A team tool's argument worth reading before saying yes (the brief it
/// starts a worker with, the message it sends), in the words it was written.
function TeamFacts({ facts }) {
  return facts.detail ? <p className="cv-bt-detail pv">{facts.detail}</p> : null
}

/// What a browser tool did, in words: the element as the agent named it,
/// the address, and the argument worth reading (typed text, a script) -
/// never a JSON dump.
function BrowserFacts({ facts }) {
  return (
    <>
      {(facts.description || facts.url) && (
        <p className="cv-bt pv">
          {facts.description && <span className="cv-bt-desc">{facts.description}</span>}
          {facts.url && <code className="cv-bt-url">{facts.url}</code>}
        </p>
      )}
      {facts.detail &&
        (facts.mono ? (
          <div className="cv-cmd pv">
            <code className="cv-cmd-text">{facts.detail}</code>
          </div>
        ) : (
          <p className="cv-bt-detail pv">{facts.detail}</p>
        ))}
    </>
  )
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

/// "Open beside chat" for each dev server a reply mentions - this
/// computer's own servers, so only on a chat that runs here.
function DevServerChips({ text, chatId }) {
  const servers = devServersIn(text)
  if (!servers.length) return null
  return (
    <div className="cv-dev-row">
      {servers.slice(0, 3).map((server) => (
        <button
          key={server.url}
          type="button"
          className="cv-dev-chip"
          onClick={() => requestBrowser({ chatId, url: server.url })}
          title={`Open ${server.url} in the browser beside this chat`}
        >
          <Globe size={12} />
          <span className="cv-dev-host">
            {server.host === '0.0.0.0' ? 'localhost' : server.host}:{server.port}
          </span>
          Open beside chat
        </button>
      ))}
    </div>
  )
}

function MarkdownBody({ text, live = false, className, tail = '', messageId }) {
  const { lang } = useLanguage()
  const cache = useRef({ text: null, live: false, html: '', at: 0, lang })
  let html = cache.current.html
  if ((cache.current.text !== text || cache.current.live !== live || cache.current.lang !== lang) &&
      (!live || shouldRenderLive(cache.current.at))) {
    html = renderMarkdown(text, { live })
    cache.current = { text, live, html, at: Date.now(), lang }
  }
  return <p className={className} data-search-message={messageId} tabIndex={messageId ? -1 : undefined}
    onClick={handleCodeCopy} dangerouslySetInnerHTML={{ __html: html + tail }} />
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
function WorkCluster({ items, active, chat }) {
  const { sessions } = useConsole()
  const [open, setOpen] = useState(false)
  useReveal((wanted) => items.some((item) => item.id === wanted), setOpen)
  const id = useId()
  const mounted = useRef(Date.now())
  const tools = items.filter((item) => item.kind === 'tool')
  const words = useSteadyWords(active ? liveWords(items, { sessions, chatId: chat.id }) : groupSentence(tools), active)
  const since = items.find((item) => Number.isFinite(item.startedAt))?.startedAt ?? mounted.current
  return (
    <div className={`cv-node cv-work${active ? ' is-live' : ''}`}>
      <button type="button" className="cv-work-head" aria-expanded={open} aria-controls={open ? id : undefined}
        onClick={() => setOpen(!open)}>
        <WorkingRing live={active} />
        <SwapText text={words} />
        {active && <Elapsed since={Math.min(since, Date.now())} />}
        <CaretRight className="rtl-flip cv-work-caret" size={12} aria-hidden="true" />
      </button>
      <MotionFold open={open}>
        {open && <ol className="cv-steps" id={id}>
          {items.map((item) => <WorkStepRow key={item.id} item={item} live={active} chat={chat} />)}
        </ol>}
      </MotionFold>
    </div>
  )
}

/// One step in an opened group: a line in words, and on a click what it
/// ran and what came back. A browser or team step reads in words; its MCP
/// name stays on hover. Never a JSON dump of its input.
function WorkStepRow({ item, live, chat }) {
  const { sessions } = useConsole()
  const [open, setOpen] = useState(false)
  useReveal((wanted) => wanted === item.id, setOpen)
  const id = useId()
  if (item.kind !== 'tool') {
    const thinking = item.kind === 'reasoning-stream' && live
    return (
      <li className="cv-step">
        <button type="button" className="cv-step-line" aria-expanded={open} aria-controls={open ? id : undefined}
          onClick={() => setOpen(!open)} disabled={!item.text}>
          <span className="cv-step-words">{reasoningLabel({ live: thinking, durationMs: item.durationMs })}</span>
          {item.text && (open ? <CaretDown size={13} aria-hidden="true" /> : <CaretRight className="rtl-flip" size={13} aria-hidden="true" />)}
        </button>
        <MotionFold open={open}><div id={id} className="cv-step-body"><MarkdownBody text={item.text} live={thinking} className="cv-reasoning-body pv" /></div></MotionFold>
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
              {files.map((file, i) => <FileChangeCard key={`${item.id}-${i}`} file={file} result={item.result} stepId={item.id} />)}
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
        <div id={id}><MarkdownBody text={item.text} live={live} className={`cv-reasoning-body pv${live ? ' live' : ''}`} /></div>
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
          <CaretRight className="rtl-flip" size={13} aria-hidden="true" />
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
    return <span className="cv-json-val cv-json-val--mono pv" title={shape.href}>{shape.label}</span>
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

/// Permission approvals keep their existing action order and wording.
export function DecisionCard({ item, onAnswer, chatId, busy, reachable, away, within }) {
  const { sessions, chats, archived, devices, thisDevice } = useConsole()
  const guard = useClickGuard(item.pending ? item.id : null)
  const command = isCommandRun(item.input) ? item.input : null
  const team = isTeamTool(item.toolName) ? teamTool(item.toolName, item.input, { ask: true, sessions, chatId }) : null
  const browser = isBrowserTool(item.toolName) ? browserTool(item.toolName, item.input) : null
  if (!item.pending) return null
  const plan = planOf(item.toolName, item.input)
  const secret = secretTarget(item.toolName, item.input, item.request)
  const options = offeredOptions(item.options, { request: item.request, secret, away })
  const place = placeInLine(requestLine({ sessions, chats, archived, devices, thisDevice }), chatId, within)
  const card = { kind: 'approval', options, request: item.request }
  const answer = (optionId) => {
    if (guard.ready() && !busy && reachable) onAnswer(item.id, optionId)
  }
  const onKeyDown = (event) => {
    const picked = cardKey(event, card, { typing: takesText(event.target), armed: guard.ready() })
    // Esc stays the chat's own: it interrupts the turn.
    if (!picked || picked === 'later') return
    event.preventDefault()
    event.stopPropagation()
    answer(picked)
  }
  return (
    <div className="cv-decision" data-decision={item.id} onKeyDown={onKeyDown}>
      {command && (
        <div className="cv-cmd pv">
          {command.description && (
            <span className="cv-cmd-desc">{command.description}</span>
          )}
          <code className="cv-cmd-text">{command.command}</code>
        </div>
      )}
      {team && <TeamFacts facts={team} />}
      {browser && <BrowserFacts facts={browser} />}
      {plan && (
        <div className="at-plan pv" tabIndex={0} role="region" aria-label={planTitle(plan)}>
          <MarkdownBody text={plan} />
        </div>
      )}
      {item.input && !plan && !command && !team && !browser && (
        <div className="cv-decision-io pv">
          <span className="cv-io-label">In</span>
          <code>{typeof item.input === 'string' ? item.input : JSON.stringify(item.input, null, 2)}</code>
        </div>
      )}
      {item.pending && item.options.length === 0 && (
        <p className="cv-decision-nochoice">
          No choices were offered - stop the session to end this turn.
        </p>
      )}
      {secret && (
        <p className="cv-decision-nochoice" role="note">
          {t('This reads a file that looks like a secret ({pattern}).', { pattern: secret })}
          {options.length < item.options.length && ` ${t('Allow it on the computer.')}`}
        </p>
      )}
      {item.pending && options.length > 0 && (
        <div className="cv-tool-actions" role="group" aria-label="Approval options">
          {options.map((option, index) => {
            const hint = ['y', 'n'].find((key) => cardKey({ key }, card) === option.id)?.toUpperCase()
            return (
              <button
                key={option.id}
                type="button"
                className={index === 0 ? 'primary' : undefined}
                disabled={busy || !reachable}
                aria-disabled={!guard.armed || undefined}
                aria-keyshortcuts={hint}
                data-decision-option
                onClick={() => answer(option.id)}
              >
                {option.label}
                {hint && !isMobile && <kbd className="at-kbd" aria-hidden="true">{hint}</kbd>}
              </button>
            )
          })}
          {/* Last in the row: a request arriving elsewhere moves no button. */}
          {place && <span className="at-place">{t('Request {position} of {total}', place)}</span>}
        </div>
      )}
    </div>
  )
}

// Claude, Codex, Pi, and OpenCode apply a model on the running thread
// (claude's own /model, codex thread/settings, pi's wire, OpenCode's
// session model route). Fast stays start-time on claude (its /fast is a
// toggle with no explicit-off form). Grok and Antigravity take a model
// when the process starts; an idle chat still changes it, and the daemon
// restarts that process onto the new model. A turn that is still working
// waits.
const LIVE_SETTINGS = {
  claude: { model: true, effort: true, fast: false },
  codex: { model: true, effort: true, fast: true },
  pi: { model: true, effort: true, fast: false },
  opencode: { model: true, effort: true, fast: false },
}

export default function ChatView({
  chat, onBack, focused = true, web = false, paired = false, onOpenPlugins = null, composerScope = null,
  compact = false, onRename = null, searchMessage = null, onSearchMessageRevealed,
  onPopOut = null, popoutHeader = false, sideChatOpen: controlledSideChatOpen = undefined, onSideChatOpenChange = null,
  popoutActionsRef = null,
}) {
  const privacy = usePrivacyMode()
  const phone = usePhoneLayout()
  const viewRef = useRef(null)
  const narrowComposer = useCompactComposer(viewRef)
  const compactControls = compact || phone || narrowComposer
  const {
    capabilities,
    capabilitiesFor,
    connection,
    sendPrompt,
    updateChatSettings,
    switchChatApp,
    answerDecision,
    stopChat,
    interruptChat,
    resumeChat,
    refreshChat,
    modelsFor,
    endpointsFor,
    endpointModelsFor,
    setChatEndpoint,
    devices,
    thisDevice,
    cloud,
    setDeviceKind,
    deleteChat,
    syncChat,
    queueMessage,
    removeQueued,
    steerQueued,
    steerMessage,
    resumeQueue,
    renameChat,
    chats,
    sessions,
    apiFor,
  } = useConsole()
  const [headerError, setHeaderError] = useState(null)
  const [refreshing, setRefreshing] = useState(false)
  const refreshInFlight = useRef(false)
  // /help and /status open the console's own dialogs; /copy and /export say
  // what they did on the line under the composer.
  const [slashDialog, setSlashDialog] = useState(null)
  const [slashNote, setSlashNote] = useState(null)
  // A synced chat may run on another device: what can be done from here.
  const access = chatAccess(chat, devices, thisDevice, cloud)
  const reachable = access === 'here' || access === 'remote'
  const canRefresh = reachable && connection.state === 'connected'
  const elsewhere = chat.executor && chat.executor !== thisDevice
  const where = elsewhere ? deviceName(devices, chat.executor) : 'this computer'
  // The chat folder's git branch and worktree label, read from whichever
  // computer executes this chat.
  const placeApi = !paired && reachable && chat.workspace ? apiFor(elsewhere ? chat.executor : null) : null
  const placeOf = useGitPlaces(placeApi, placeApi ? [chat.workspace] : [])
  const gitPlace = placeApi ? placeWords(placeOf(chat.workspace)) : null
  const blockedDevice = privacy ? 'The other device' : where
  const blocked = {
    offline: `${blockedDevice} is offline - this copy is read-only until it is back`,
    'not-machine': `${blockedDevice} can't run chats for your other devices yet - turn that on to continue here`,
    'signed-out': 'Sign in to Cloud to continue this chat',
    gone: `${blockedDevice} left your Cloud - this copy is read-only`,
  }[access]
  const composerKey = scopedComposerKey(chat.id, composerScope)
  const [text, setText, captureDraft] = useComposerDraft(composerKey)
  const [busy, setBusy] = useState(false)
  const [savingPermission, setSavingPermission] = useState(false)
  const [error, setError] = useState(null)
  const [runError, setRunError] = useState(null)
  const [picker, setPicker] = useState(null)
  const { exiting, cancelExit, dismiss } = usePickerDismissal(setPicker)
  const pickerLeaving = exiting != null && exiting !== 'effort'
  const effortLeaving = exiting === 'effort'
  const [models, setModels] = useState([])
  const [modelsPending, setModelsPending] = useState(true)
  // Custom endpoints on the machine running this chat: the records and
  // what each enabled one lists today. A stopped chat can switch between
  // them - resume lands the change; a live chat keeps its binding.
  const [endpoints, setEndpoints] = useState([])
  const [endpointModels, setEndpointModels] = useState([])
  const [manageModels, setManageModels] = useState(false)
  const [managingHarnesses, setManagingHarnesses] = useState(false)
  const [revertModal, setRevertModal] = useState(null)
  const [internalSideChatOpen, setInternalSideChatOpen] = useState(false)
  const sideChatOpen = controlledSideChatOpen !== undefined ? controlledSideChatOpen : internalSideChatOpen
  const setSideChatOpen = (next) => {
    const resolved = typeof next === 'function' ? next(sideChatOpen) : next
    if (onSideChatOpenChange) onSideChatOpenChange(resolved)
    else setInternalSideChatOpen(resolved)
  }
  const headerBridgeRef = useRef(null)
  const [sideAnchor, setSideAnchor] = useState(null)
  const [sideQuestion, setSideQuestion] = useState('')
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
  const [canvasOpen, setCanvasOpen] = useState(false)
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
    setSessionApprovals((current) => {
      const remaining = current.filter((a) => a.id !== resolved?.id)
      if (remaining.length === 0 && decisionId !== 'deny') {
        setCarryOnReady(true)
      }
      return remaining
    })
    if (decisionId === 'allow_conversation') {
      void loadSessionGovernance()
    }
  }
  const openSideChat = ({ anchor = null, question = '' } = {}) => {
    if (anchor) setSideAnchor(anchor)
    if (question) setSideQuestion(question)
    setSideChatOpen(true)
  }
  const handleEditAndRewind = async (item) => {
    if (rewindingId || paired) return
    const check = canRewindMessage(chat, item, { thisDevice, allowRemote: !paired && reachable })
    if (!check.allowed) {
      setHeaderError(check.reason)
      return
    }
    setRewindingId(item.id)
    setHeaderError(null)
    try {
      const forkResult = await forkBeforeMessage(
        apiFor(elsewhere ? chat.executor : null),
        chat.id,
        item.id,
        { exclusive: true },
      )
      const seed = buildRewindSeed({ forkResult, originalPrompt: item.text ?? '' })
      if (seed.chatId) {
        requestApp('open-chat', {
          chatId: seed.chatId,
          session: seed.session,
          draft: seed.draft,
        })
      }
    } catch (rewindErr) {
      setHeaderError(errorCopy(rewindErr))
    } finally {
      setRewindingId(null)
    }
  }
  const accountState = useAppAccounts(
    apiFor,
    elsewhere ? chat.executor : null,
    !paired && reachable && chat.appAccountId ? chat.harness : null,
  )
  const boundAccount = accountState.accounts.find((account) => account.id === chat.appAccountId)
  const planAccount = boundAccount?.auth_kind === CHATGPT_PLAN
  const waitingForBoundAccount = Boolean(chat.appAccountId && !boundAccount)
  const [remoteCatalog, setRemoteCatalog] = useState(null)
  const [appError, setAppError] = useState(null)
  const [appAttempt, setAppAttempt] = useState(0)
  const [customDraft, setCustomDraft] = useState('')
  const scrollRef = useRef(null)
  const composerBoxRef = useRef(null)
  const inputRef = useRef(null)
  const threadRef = useRef(null)
  const followLatest = useRef(true)
  const rail = railItems(chat)
  const quiet = workRail(rail)
  const activity = railActivity(quiet, chat.status, { reachable })
  // A worker's first message is the brief its lead gave it.
  const firstPrompt = rail.find((item) => item.kind === 'message' && item.role === 'user')
  const firstBrief = chat.parent ? firstPrompt?.id ?? null : null
  const pendingDecision = rail.find((item) => item.kind === 'decision' && item.pending)
  const questions = activeQuestions(rail)
  const blockingQuestion = questions.find(({ model }) => model.blocking)
  const pendingQuestion = (blockingQuestion ?? questions[0])?.item
  const delivery = composerDelivery(chat.status, pendingQuestion)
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
  const canCompose = alive || Boolean(chat.resumable)
  // Approvals keep their normal queue behavior; questions use a separate answer form.
  const turnOpen = chat.status === 'running' || chat.status === 'waiting'
  const queue = chat.queue ?? []
  // What rides the next message besides its words: pictures, and elements
  // picked in the browser (attachments.js keeps them per composer).
  const attached = useAttachments(composerKey)
  const localHarness = (capabilities?.harnesses ?? []).find((h) => h.id === chat.harness)
  const appCaps = remoteCatalog?.device === chat.executor ? remoteCatalog?.caps : null
  useEffect(() => {
    if (!elsewhere) return
    let cancelled = false
    setAppError(null)
    if (!reachable) { setAppError(`Connect to ${where} to choose an App.`); return }
    capabilitiesFor(chat.executor).then(caps => {
      if (cancelled) return
      if (caps) setRemoteCatalog({ device: chat.executor, caps })
      else setAppError(`Could not load Apps on ${where}.`)
    }).catch(() => { if (!cancelled) setAppError(`Could not load Apps on ${where}.`) })
    return () => { cancelled = true }
  }, [elsewhere, chat.executor, reachable, capabilitiesFor, appAttempt, where])
  const appsOnExecutor = elsewhere ? appCaps : capabilities
  const availableApps = (appsOnExecutor?.harnesses ?? []).filter(pickable)
  const appSwitch = appSwitchAvailability({
    reachable: canRefresh,
    supported: appsOnExecutor?.chat_app_switch === true,
    busy: busy || savingPermission || turnOpen || Boolean(pendingDecision) || questions.length > 0,
    queued: queue.length > 0,
  })
  // Only the executor's App row can decide what its driver carries.
  const attachmentHarness = elsewhere ? appCaps?.harnesses?.find((h) => h.id === chat.harness) : localHarness
  const harness = attachmentHarness ?? localHarness
  const permissionWords = planAccount || waitingForBoundAccount ? [] : attachmentHarness?.permission_modes ?? []
  const permissionTitle = permissionWords.some((word) => word?.native) ? 'Mode' : 'Permission'
  const permissionItems = permissionModeItems(permissionWords)
  const defaultPermission = resolvePermissionWord(permissionWords, attachmentHarness?.default_permission)
  const takesImages = takesPictures(attachmentHarness, chat.harness)
  // What this window calls the chat's harness: the daemon's own name when the
  // harness list has a row for it (a plugin harness is only named there),
  // else the id the chat carries.
  const harnessText = harnessLabel(harness ?? chat.harness)
  const bound = outgoing(text, attached, { images: takesImages, app: harnessText ?? 'This App', remote: Boolean(elsewhere) }).error
  const hasDraft = text.trim().length > 0 || attached.length > 0
  const canSend = hasDraft && canCompose && !busy && !savingPermission && reachable && !bound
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
  const canChange = planAccount
    ? { model: true, effort: false, fast: false }
    : chat.running
    ? live
    : { model: true, effort: true, fast: Boolean(harness?.fast_supported) }
  // The catalog row for the chat's model, matched by pick word or by the
  // resolved id a running session reports back - the row either way, so
  // the chip's name never changes when the first turn resolves the id.
  const currentModel = findModel(models, chat.model)
  const efforts = currentModel?.reasoning_efforts ?? []
  // The picker's custom rows, grouped under each endpoint's name. A
  // composite id carries the endpoint back out (model ids never hold a
  // newline - the daemon rejects control characters).
  const customEndpoints = !paired && !chat.appAccountId && Boolean(harness?.custom_endpoint_supported)
  const customItems = (customEndpoints ? endpointModels : []).map((m) => ({
    id: `${m.endpoint_id}\n${m.model}`,
    name: prettyModelName(m.display_name ?? m.model),
    group: m.endpoint_name,
    endpointId: m.endpoint_id,
    model: m.model,
  }))
  const modelItems = [
    ...models.map((m) => ({
      id: m.model,
      name: prettyModelName(m.display_name ?? m.model, chat.harness),
      resolved_model: m.resolved_model,
      // The harness's own two extra facts, where its catalog carries them:
      // the second line and the hover sentence, as sent.
      detail: m.detail ?? null,
      note: m.note ?? null,
    })),
    ...customItems,
  ]
  const endpointById = new Map(endpoints.map((e) => [e.id, e]))
  const chatEndpointName = chat.endpoint_id ? (endpointById.get(chat.endpoint_id)?.name ?? 'a custom endpoint') : null
  const defaultEndpoint = chat.appAccountId ? null : endpoints.find((e) => e.is_default) ?? null
  const canSwitchEndpoint = !chat.running && reachable && customEndpoints
  const reloadEndpoints = async () => {
    if (!customEndpoints) return
    const rows = (await endpointsFor(chat.harness, elsewhere ? chat.executor : null).catch(() => [])) ?? []
    setEndpoints(rows)
    const live = rows.filter((e) => e.enabled)
    if (!live.length) {
      setEndpointModels([])
      return
    }
    const lists = await Promise.all(
      live.map((e) => endpointModelsFor(e.id, elsewhere ? chat.executor : null).catch(() => [])),
    )
    setEndpointModels(lists.flat())
  }
  // The / and @ menus, asking the machine that runs this chat.
  const cloudReady = signedIn(cloud)
  const menus = useComposerMenus({
    text,
    setText,
    inputRef,
    harness: chat.harness,
    sessionId: chat.id,
    deviceId: elsewhere ? chat.executor : null,
    inChat: true,
    cloudReady,
    enabled: canCompose && reachable,
    choicesFor: (arg) => {
      if (arg === 'model') return modelItems.map((m) => ({ id: m.id, name: m.name }))
      if (arg === 'effort') return efforts.map((e) => ({ id: e }))
      if (arg === 'fast') return [{ id: 'on' }, { id: 'off' }]
      if (arg === 'permission' || arg === 'permissions') return permissionWords.map((w) => ({ id: w.w, name: w.l }))
      return []
    },
  })

  // The browser pane's "attach to the chat" lands here: appended to the
  // draft, then the focus comes back so the user keeps writing. Claimed
  // again on focus, so the focused composer wins when panes split.
  const attach = (snippet) => {
    setText((draft) => (draft ? `${draft}\n\n${snippet}` : snippet))
    requestAnimationFrame(() => inputRef.current?.focus())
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
    disabled: !canCompose || !reachable || busy,
    onError: setError,
    refuse: takesImages ? null : takesNoPictures(harnessText ?? 'This app'),
    inputRef, setText, workspace: chat.workspace ?? null,
    deviceId: chat.executor || thisDevice, projectId: elsewhere ? null : undefined,
    onReference: () => menus.begin('@'),
    onCommands: () => menus.begin('/'),
    onPlugins: onOpenPlugins,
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
      requestApp('new-chat', { chatId: chat.id })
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
    if (name === 'btw') {
      openSideChat({ question: arg ?? '' })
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
      if (!arg) throw new Error(`/${name} needs a choice - pick one from its menu`)
      const key = { model: 'model', effort: 'effort', permissions: 'permissionMode' }[name]
      await updateChatSettings(chat.id, { [key]: arg })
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

  // The message as it goes: RMA's commands run and leave it; what
  // remains goes to the harness with the chats it points at, its pictures,
  // and the picked elements' words. A message that can't carry what is
  // attached is refused before any command runs.
  const prepare = async () => {
    // A command this App can only run in its terminal is refused here, with
    // the reason, and the draft stays.
    const refused = refusalFor(text.trim(), menus.commands)
    if (refused) throw new Error(refused)
    const { run, text: message } = takeCommands(text.trim(), [
      ...ownCommands({ inChat: true, cloud: cloudReady }),
      ...menus.appCommands,
    ])
    const sent = attached
    const payload = outgoingOrThrow(message, sent, {
      images: takesImages,
      app: harnessText ?? 'This app',
      remote: Boolean(elsewhere),
    })
    for (const command of run) await runCommand(command)
    return { message: payload.text, pointed: mentionedChats(message, chats), attachments: payload.attachments, sent }
  }

  // What was sent leaves the composer; anything the browser added meanwhile
  // stays.
  const clearSent = (sent) => {
    for (const item of sent) removeAttachment(composerKey, item.id)
  }

  useEffect(() => {
    let cancelled = false
    setModels([])
    setEndpoints([])
    setEndpointModels([])
    if (waitingForBoundAccount) {
      setModelsPending(accountState.loading)
      return
    }
    if (!canChange.model && !canChange.effort) {
      setModelsPending(false)
      return
    }
    setModelsPending(true)
    // A failed read is asked again until it answers (catalog-read.js); until
    // then the picker is empty rather than waiting on a read that is not
    // coming.
    const stopModels = readCatalog(
      () => planAccount
        ? apiFor(null).appAccountModels(chat.harness, chat.appAccountId)
        : modelsFor(chat.harness, elsewhere ? chat.executor : null),
      {
        onList: (list) => {
          if (cancelled) return
          setModels(list)
          setModelsPending(false)
        },
        onFail: () => {
          if (cancelled) return
          setModels([])
          setModelsPending(false)
        },
      },
    )
    if (customEndpoints) {
      endpointsFor(chat.harness, elsewhere ? chat.executor : null).then((rows) => {
        if (cancelled) return
        setEndpoints(rows ?? [])
        const live = (rows ?? []).filter((e) => e.enabled)
        if (!live.length) {
          setEndpointModels([])
          return
        }
        Promise.all(
          live.map((e) => endpointModelsFor(e.id, elsewhere ? chat.executor : null).catch(() => [])),
        ).then((lists) => {
          if (cancelled) return
          setEndpointModels(lists.flat())
        })
      }).catch(() => {
        if (!cancelled) {
          setEndpoints([])
          setEndpointModels([])
        }
      })
    } else {
      setEndpoints([])
      setEndpointModels([])
    }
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
  }, [chat.harness, chat.appAccountId, planAccount, waitingForBoundAccount, accountState.loading,
    connection.state, customEndpoints, elsewhere ? chat.executor : null])

  const hidePicker = () => dismiss(picker?.kind)
  const leaveEffort = () => dismiss('effort')
  const composerMenu = {
    onClose: hidePicker,
    opener: picker?.opener,
    place: 'above',
    leaving: pickerLeaving,
  }
  const openModelSettings = () => {
    cancelExit()
    setPicker(null)
    setManageModels(true)
  }
  const togglePicker = (kind) => (event) => {
    if (picker?.kind === kind) {
      dismiss(kind)
      return true
    }
    const opener = composerOpener(composerBoxRef.current, kind, event?.currentTarget)
    if (!opener) return false
    cancelExit()
    setPicker({ kind, opener })
    return true
  }
  const toggleEffort = togglePicker('effort')

  async function saveChatOptions(settings, { finish = false } = {}) {
    if (finish) {
      cancelExit()
      setPicker(null)
      setBusy(true)
    }
    setError(null)
    try {
      await updateChatSettings(chat.id, settings)
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason))
    } finally {
      if (finish) setBusy(false)
    }
  }

  const changeSettings = (settings) => saveChatOptions(settings, { finish: true })

  // A stopped chat's endpoint switch lands on resume; a live chat
  // refuses with 409 - the chip only opens where a switch can land.
  const changeEndpoint = async (endpointId) => {
    setPicker(null)
    setBusy(true)
    setError(null)
    try {
      await setChatEndpoint(chat.id, endpointId || null, elsewhere ? chat.executor : null)
    } catch (err) {
      setError(err.message ?? String(err))
    } finally {
      setBusy(false)
    }
  }

  const chooseModelId = (id) => {
    const custom = customItems.find((m) => m.id === id)
    if (custom) {
      // A custom row implies its endpoint - but only where a switch
      // can land. On a live chat the model still changes; the endpoint
      // stays the binding it started with and resume picks it up.
      if (canSwitchEndpoint && custom.endpointId !== (chat.endpoint_id ?? null)) {
        changeEndpoint(custom.endpointId).then(() => changeSettings({ model: custom.model }))
      } else {
        changeSettings({ model: custom.model })
      }
    } else {
      changeSettings({ model: id })
    }
  }

  useLayoutEffect(() => {
    const el = scrollRef.current
    if (!el) return
    followLatest.current = true
    const keepLatest = () => {
      if (followLatest.current) el.scrollTop = el.scrollHeight
    }
    // Follow streaming content and composer/keyboard resizing only if the
    // reader hasn't scrolled away. A new question has its own jump action.
    keepLatest()
    const ro = new ResizeObserver(keepLatest)
    ro.observe(el)
    if (threadRef.current) ro.observe(threadRef.current)
    return () => ro.disconnect()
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

  const send = async () => {
    if (!canSend) return
    const btw = !paired ? parseBtwCommand(text) : null
    if (btw) {
      const clearSentDraft = captureDraft()
      advanceComposerDraft(composerKey)
      openSideChat({ question: btw.question })
      clearSentDraft()
      setError(null)
      return
    }
    const clearSentDraft = captureDraft()
    advanceComposerDraft(composerKey)
    setBusy(true)
    setError(null)
    setSlashNote(null)
    try {
      const { message, pointed, attachments, sent } = await prepare()
      if (message || attachments.length) {
        followLatest.current = true
        if (!alive && chat.resumable) {
          try {
            await resumeChat(chat.id)
          } catch (err) {
            // Another device may have resumed the chat just before this send.
            if (!/already running/i.test(err?.message ?? '')) throw err
          }
        }
        if (delivery.send === 'queue') await queueMessage(chat.id, message, pointed, attachments)
        else if (delivery.send === 'dismiss') await steerMessage(chat.id, message, pointed, attachments, { dismissQuestions: true })
        else await sendPrompt(chat.id, message, pointed, attachments)
      }
      clearSent(sent)
      clearSentDraft()
    } catch (err) {
      // A refused picture (an app that reads none, over 5 MB, past what
      // Cloud carries) is the daemon's or the console's sentence.
      setError(errorCopy(err))
    } finally {
      setBusy(false)
    }
  }

  // A draft is never routed as a reply by Enter. This explicit action
  // targets the decision ID, not whatever turn happens to be active.
  const replyWithDraft = async () => {
    if (!blockingQuestion?.model.canReplyWithText || !reachable || busy || !text.trim() || attached.length) return
    const clearSentDraft = captureDraft()
    advanceComposerDraft(composerKey)
    setBusy(true)
    setError(null)
    try {
      await answerDecision(blockingQuestion.item.id, { kind: 'text', text })
      clearSentDraft()
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setBusy(false)
    }
  }

  const answer = async (decisionId, choice) => {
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
  const permissionValue = chat.permissionMode ?? chat.permission_mode
  const resolvedPermission = resolvePermissionWord(permissionWords, permissionValue)
  const permissionLabel = permissionModeLabel(
    permissionWords,
    permissionValue,
    attachmentHarness?.default_permission,
  )
  const canPickPermission = permissionItems.length > 0 && reachable && !savingPermission
  const changePermission = async (id) => {
    if (!canPickPermission) return
    setPicker(null)
    setSavingPermission(true)
    setError(null)
    try {
      await updateChatSettings(chat.id, { permissionMode: id })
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
  useShortcut('pick-model', () => canChange.model && modelItems.length ? togglePicker('model')() : false, focused)
  useShortcut('pick-harness', () => togglePicker('harness')(), focused)
  useShortcut('pick-effort', () =>
    canChange.effort && efforts.length > 0 ? toggleEffort() : false, focused)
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
    if (!canChange.model || !models[i]) return false
    changeSettings({ model: models[i].model })
  }, focused)
  usePaletteSource(
    'model',
    () =>
      canChange.model && models.length
        ? {
            title: 'Switch model',
            items: models.map((m) => ({
              id: m.model,
              name: prettyModelName(m.display_name ?? m.model, chat.harness),
              icon: null,
            })),
            selectedId: currentModel?.model ?? chat.model,
            choose: (id) => changeSettings({ model: id }),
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
  // Steer (Ctrl+Enter): into the running turn now; with nothing running
  // it is an ordinary send.
  const steerNow = async () => {
    if (!canSend) return false
    const btw = !paired ? parseBtwCommand(text) : null
    if (btw) {
      const clearSentDraft = captureDraft()
      advanceComposerDraft(composerKey)
      openSideChat({ question: btw.question })
      clearSentDraft()
      setError(null)
      return
    }
    if (delivery.steer !== 'steer') return send()
    advanceComposerDraft(composerKey)
    setBusy(true)
    setError(null)
    const clearSentDraft = captureDraft()
    try {
      const { message, pointed, attachments, sent } = await prepare()
      if (message || attachments.length) await steerMessage(chat.id, message, pointed, attachments)
      clearSent(sent)
      clearSentDraft()
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setBusy(false)
    }
  }
  useShortcut('steer', steerNow, focused)
  useShortcut('latest-change', () => {
    const newest = chat.timeline?.findLast((item) => item.kind === 'tool' && fileChangeCards(item).length)
    if (!newest) {
      setSlashNote(t('No changes in this chat yet.'))
      return
    }
    followLatest.current = false
    revealStore.toggle(newest.id)
  }, focused)
  // Keep the draft and queue unchanged if a picture can't be recovered
  // or the queued message already started on another device.
  const pullBack = (message) => {
    if (busy || !reachable) return
    return control(async () => {
      const api = apiFor(elsewhere ? chat.executor : null)
      const pictures = await Promise.all((message.images ?? []).map(async (image) => ({
        kind: 'image', name: 'Picture', mime: image.mime,
        dataUrl: await chatImageDataUrl(api, image, elsewhere ? chat.id : null),
      })))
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
  const hintSteer = useHint('steer')
  const hintModel = useHint('pick-model')
  const hintEffort = useHint('pick-effort')
  const hintPermission = useHint('pick-permission')

  const renderRailItem = (item) => (
    <ComponentBoundary key={item.id} label="Transcript item">
      <RenderPart render={() => drawRailItem(item)} />
    </ComponentBoundary>
  )

  const drawRailItem = (item) => {
    if (item.kind === 'work') {
      return <WorkCluster key={item.id} items={item.items} active={activity?.workId === item.id} chat={chat} />
    }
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
        <MarkdownBody
          key={item.id}
          text={item.text}
          live
          className="cv-node cv-agent pv"
          tail='<span class="cv-caret" aria-hidden="true"></span>'
        />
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
        // The words, then the pictures sent with them, plus rewind and /btw controls.
        const rewindCheck = !paired ? canRewindMessage(chat, item, { thisDevice, allowRemote: reachable }) : null
        const userActions = !paired && item.id ? (
          <div className="cv-user-actions">
            <button
              type="button"
              className="cv-user-action"
              disabled={!rewindCheck?.allowed || rewindingId === item.id}
              title={rewindCheck?.allowed ? 'Fork this chat before this prompt and edit it' : rewindCheck?.reason}
              onClick={() => handleEditAndRewind(item)}
            >
              <ArrowUUpLeft size={16} aria-hidden="true" />
              {rewindingId === item.id ? 'Rewinding…' : 'Edit & rewind'}
            </button>
            <button
              type="button"
              className="cv-user-action"
              title="Ask a /btw side question about this message"
              onClick={() => openSideChat({ anchor: { message_id: item.id, excerpt: item.text ?? '' } })}
            >
              <ChatCircleText size={16} aria-hidden="true" />
              Ask /btw
            </button>
          </div>
        ) : null
        if (item.images?.length) {
          return (
            <div key={item.id} className="cv-user" data-search-message={item.id} tabIndex={-1}>
              {item.text && <div className="pv">{item.text}</div>}
              <ChatImages images={item.images} chat={chat} label="Attached picture" />
              {userActions}
            </div>
          )
        }
        return (
          <div key={item.id} className="cv-user" data-search-message={item.id} tabIndex={-1}>
            <div className="pv">{item.text}</div>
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
      if (item.role === 'note') return <p key={item.id} className="cv-node cv-note pv">{item.text}</p>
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
          </div>
        )
      }
      // Agent messages are markdown - the harness's own output
      // shape - rendered through the escape-first mini renderer,
      // parsed once per message (MarkdownBody's cache). A dev
      // server it names on a chat running here gets its "Open
      // beside chat" chip.
      if (BESIDE && !elsewhere && devServersIn(item.text).length) {
        return (
          <div key={item.id} className="cv-node cv-agent-wrap" data-search-message={item.id} tabIndex={-1}>
            <MarkdownBody text={item.text} className="cv-agent pv" />
            <DevServerChips text={item.text} chatId={chat.id} />
          </div>
        )
      }
      return <MarkdownBody key={item.id} text={item.text} className="cv-node cv-agent pv" messageId={item.id} />
    }
    const question = chatQuestion(item)
    if (question) return <QuestionCard key={item.id} item={item} model={question} onAnswer={answerDecision} busy={busy} reachable={reachable} />
    // The matching tool run already tells the story of a settled approval.
    if (!item.pending && item.toolName && toolCalls.has(`${item.toolName}|${JSON.stringify(item.input)}`)) return null
    return (
      <section key={item.id} className={`cv-node cv-input-panel${item.pending ? ' is-pending' : ''}`} data-search-message={item.id} tabIndex={-1}>
        <div className="cv-tool-line">
          {item.pending && <span className="cv-tool-state" role="status">Needs approval</span>}
          <span className="cv-tool-name" title={isTeamTool(item.toolName) || isBrowserTool(item.toolName) ? item.toolName : undefined}>
            {isTeamTool(item.toolName)
              ? teamTool(item.toolName, item.input, { ask: true, sessions, chatId: chat.id }).label
              : isBrowserTool(item.toolName) ? browserTool(item.toolName, item.input).label
              : planOf(item.toolName, item.input) ? t('Plan ready') : toolTitle(item.toolName) ?? 'Decision'}
          </span>
          {!item.pending && <span className="cv-tool-state">{item.state === 'retired' ? 'Unanswered' : `Answered: ${decisionAnswer(item)}`}</span>}
        </div>
        <MotionFold open={item.pending}>
          <DecisionCard item={item} onAnswer={answer} chatId={chat.id} busy={busy} reachable={reachable} away={web || paired || isMobile || Boolean(elsewhere)}
            within={rail.filter((each) => each.kind === 'decision' && each.pending).indexOf(item)} />
        </MotionFold>
      </section>
    )
  }

  const canRevert = !paired && reachable && Boolean(chat.workspace)
  if (popoutActionsRef) {
    const rights = chatRights(chat, {
      access,
      web,
      paired,
      cloudReady,
      canRename: onRename,
      canManageAccount: !paired,
      canPopOut: false,
    })
    popoutActionsRef.current = {
      rights,
      accountDisconnected: boundAccount?.status === 'disconnected',
      copyable: canCopyChat(chat),
      cleanCopyable: canCopyChat(chat, { conversationOnly: true }),
      canRevert,
      gitPlace,
      app: harnessText,
      device: elsewhere ? where : null,
      openDetails: () => setSlashDialog('status'),
      refresh: canRefresh && !refreshing ? handleRefresh : null,
      copy: () => headerControl(copyConversation),
      copyClean: () => headerControl(() => copyConversation({ conversationOnly: true })),
      openRevert: canRevert ? () => setRevertModal({ turn: null }) : null,
      openAccount: !paired ? () => setManagingHarnesses(chat.harness) : null,
      askSync: () => headerBridgeRef.current?.askSync?.(),
      askDelete: () => headerBridgeRef.current?.askDelete?.(),
      toggleSideChat: !paired ? () => setSideChatOpen((open) => !open) : null,
    }
  }

  return (
    <div ref={viewRef} className="chatview">
      <ComponentBoundary key={chat.id + ":header"} label="Chat header">
        <ChatHeader
          chat={chat}
          app={harnessText}
          device={elsewhere ? where : null}
          gitPlace={gitPlace}
          access={access}
          web={web}
          paired={paired}
          cloudReady={cloudReady && !planAccount && !waitingForBoundAccount}
          error={headerError}
          onClearError={() => setHeaderError(null)}
          onRename={onRename}
          onDetails={() => setSlashDialog('status')}
          onRefresh={handleRefresh}
          canRefresh={canRefresh}
          refreshing={refreshing}
          onCopy={() => headerControl(copyConversation)}
          onCopyClean={() => headerControl(() => copyConversation({ conversationOnly: true }))}
          onAccount={!paired ? () => setManagingHarnesses(chat.harness) : null}
          accountDisconnected={boundAccount?.status === 'disconnected'}
          onSync={() => headerControl(() => syncChat(chat.id))}
          onDelete={() => headerControl(() => deleteChat(chat.id))}
          onMakeMachine={() => headerControl(() => setDeviceKind(chat.executor, 'machine'))}
          onSideChat={!paired ? () => setSideChatOpen((open) => !open) : null}
          sideChatOpen={sideChatOpen}
          onRevert={canRevert ? () => setRevertModal({ turn: null }) : null}
          onPopOut={!popoutHeader ? onPopOut : null}
          noticesOnly={popoutHeader}
          actionBridgeRef={popoutHeader ? headerBridgeRef : null}
        />
      </ComponentBoundary>
      {/* The workers this chat's agent started: each one's state, a way
          into it, Stop. Only for a chat that has workers. */}
      <ComponentBoundary key={chat.id + ":team"} label="Team status">
        <TeamBar chat={chat} canAct={reachable} />
      </ComponentBoundary>
      {!paired && (activeBotId || canvasOpen || sessionApprovals.length > 0 || carryOnReady) && (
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
          <div className="cv-scroll" ref={scrollRef} onScroll={(event) => {
            const el = event.currentTarget
            followLatest.current = el.scrollHeight - el.scrollTop - el.clientHeight <= 32
          }}>
            <div className="cv-thread" ref={threadRef}>
              {rail.length === 0 && !activity?.label && <p className="cv-node cv-note">The transcript will appear here.</p>}
              {quiet.map(renderRailItem)}
              {activity?.label && <ComponentBoundary key={activity.waitKey} label="Activity indicator" fallback={null}>
                <ChatWait label={activity.label} />
              </ComponentBoundary>}
            </div>
          </div>

          <ComponentBoundary key={chat.id + ":composer"} label="Composer">
          <div className="cv-composer">
        {/* On the phone the browser never opens by itself: the chat says
            the agent is in it, and a tap opens the browser. */}
        {isMobile && isBrowsing(chat) && (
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
        <div className="cv-box" ref={composerBoxRef} onDragOver={attachInput.onDragOver} onDrop={attachInput.onDrop}>
          {menus.element}
          {blockingQuestion?.model.canReplyWithText && (
            <div className="cv-question-composer-actions">
              <button type="button" className="cv-question-reply" onClick={replyWithDraft}
                disabled={!reachable || busy || !text.trim() || attached.length > 0}
                title={attached.length ? 'A question reply can only contain text' : undefined}>
                Reply to question with draft
              </button>
            </div>
          )}
          {queue.length > 0 && (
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
                  <span>{queue.length} queued</span>
                )}
              </div>
              {queue.map((message) => (
                <div key={message.id} className="cv-queue-row">
                  <span className="cv-queue-text pv">{message.text}</span>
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
                    <button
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
                    </button>
                    <button
                      type="button"
                      className="cv-queue-steer"
                      title={blockingQuestion ? 'This message stays queued while the App waits for an answer' : hintSteer(steerLabel)}
                      disabled={!reachable || Boolean(blockingQuestion)}
                      onClick={() => control(() => steerQueued(chat.id, message.id))}
                    >
                      <ArrowUpRight size={14} weight="bold" />
                      {steerButton}
                    </button>
                  </span>
                </div>
              ))}
            </div>
          )}
          <AttachmentChips composerKey={composerKey} takesImages={takesImages} app={harnessText ?? 'This app'} />
          <textarea
            ref={inputRef}
            dir="auto"
            aria-label="Message"
            value={text}
            onFocus={() => {
              claimText()
              claimPictures()
            }}
            onPaste={attachInput.onPaste}
            onChange={(e) => {
              setText(e.target.value)
              menus.track(e)
            }}
            onKeyUp={menus.track}
            onClick={menus.track}
            onKeyDown={(e) => {
              // The / and @ menus take their keys first.
              if (menus.onKeyDown(e)) return
              // A phone's keyboard Enter is a new line; the send button sends.
              // Ctrl/Cmd+Enter is Steer's (the keyboard catalog's).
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
              blocked ??
              (canCompose
                ? delivery.send === 'dismiss'
                  ? 'Send a message'
                  : pendingDecision
                  ? 'Decide above - or queue a message'
                  : turnOpen
                    ? 'Queue a message'
                    : 'Send a message'
                : 'This chat never started. Start a new chat to try again.')
            }
            disabled={!canCompose || !reachable}
            spellCheck={false}
          />
          <div className={`cv-foot${compactControls ? ' is-compact-composer' : ''}`}>
            {attachInput.button}
            {compactControls && <button type="button" className="nc-compact-app" data-picker="harness"
              onClick={togglePicker('harness')} aria-haspopup="listbox"
              aria-expanded={picker?.kind === 'harness'}
              title="Switch App in this chat" aria-label={`App: ${harnessText}`}>
              <HarnessMark harness={chat.harness} size={16} />
              <span className="nc-control-label">{harnessText}</span>
              <CaretDown className="nc-picker-caret" size={13} aria-hidden="true" />
            </button>}
            <div className="nc-pickers">
              {/* The App changes, not the chat or its composer. */}
              {!compactControls && <button
                type="button"
                className="nc-meta"
                onClick={togglePicker('harness')}
                aria-haspopup="listbox"
                aria-expanded={picker?.kind === 'harness'}
                data-picker="harness"
                aria-label={`App: ${harnessText}`}
                title="Switch App in this chat"
              >
                <HarnessMark harness={chat.harness} size={16} />
                {harnessText}
                <CaretDown className="nc-picker-caret" size={13} aria-hidden="true" />
              </button>}
              {picker?.kind === 'harness' && <PickerMenu label="App" portal place="above" searchPlaceholder="Search apps"
                items={!appsOnExecutor && !appError ? [{ id: '__loading__', name: 'Loading Apps…', disabled: true }] : availableApps.map(app => ({ id: app.id, name: harnessLabel(app), disabled: app.id !== chat.harness && !appSwitch.allowed }))}
                groups={null} selectedId={chat.harness} leaving={pickerLeaving} onClose={hidePicker} opener={picker.opener}
                note={appError ?? (appsOnExecutor ? appSwitch.note : null)}
                renderIcon={app => <HarnessMark harness={app.id} size={16} />}
                onChoose={id => {
                  if (pickerLeaving) return
                  if (id === chat.harness) { hidePicker(); return }
                  if (!appSwitch.allowed || !availableApps.some(app => app.id === id)) return
                  cancelExit()
                  setPicker(null)
                  void control(() => switchChatApp(chat.id, chat.harness, id))
                }}
                footer={appError ? <button type="button" onClick={() => setAppAttempt(n => n + 1)}>Retry</button>
                  : !paired && reachable ? <button type="button" onClick={() => { hidePicker(); setManagingHarnesses(true) }}>Manage apps…</button> : null}
              />}
              {modelsPending && !chat.model ? (
                <span className="nc-skeleton" aria-hidden="true" />
              ) : canChange.model ? (
                <button
                  type="button"
                  className="nc-meta nc-meta--picker"
                  onClick={togglePicker('model')}
                  aria-haspopup="listbox"
                  aria-expanded={picker?.kind === 'model'}
                  data-picker="model"
                  data-unset={!chat.model || undefined}
                  title={hintModel('Model - applies to the next turn')}
                >
                  <span className="nc-picker-value">
                    <span className="nc-control-label">{chat.model ? modelDisplayName(models, chat.model, chat.harness) : 'Model'}</span>
                    <CaretDown className="nc-picker-caret" size={13} aria-hidden="true" />
                  </span>
                </button>
              ) : (
                chat.model && (
                  <span className="nc-meta nc-static" title={chat.model}>
                    {modelDisplayName(models, chat.model, chat.harness)}
                  </span>
                )
              )}
              {picker?.kind === 'model' && (
                <PickerMenu
                  label="Model"
                  portal
                  searchPlaceholder="Search models"
                  compact
                  items={modelItems}
                  groups={customItems.length > 0}
                  selectedId={chat.model ?? ''}
                  onChoose={chooseModelId}
                  {...composerMenu}
                  renderSubline={(m) =>
                    m.group ? <span className="nc-item-sub">via {m.group}</span> : null
                  }
                  footer={
                    customEndpoints ? (
                      <button
                        type="button"
                        onClick={openModelSettings}
                      >
                        Manage models…
                      </button>
                    ) : null
                  }
                />
              )}
              {canChange.effort && efforts.length > 0 && (
                <div className="nc-effort-wrap">
                  <button
                    type="button"
                    className="nc-meta nc-meta--picker"
                    onClick={toggleEffort}
                    aria-haspopup="dialog"
                    aria-expanded={picker?.kind === 'effort'}
                    data-picker="effort"
                    title={hintEffort("The app's own effort")}
                  >
                    <span className="nc-picker-value">
                      {chat.fast && harness?.fast_supported === true && (
                        <Lightning size={12} weight="fill" className="nc-effort-chip-fast" aria-hidden="true" />
                      )}
                      <EffortLabel text={effortLabel(chat.effort)} />
                      <CaretDown className="nc-picker-caret" size={13} aria-hidden="true" />
                    </span>
                  </button>
                  {(picker?.kind === 'effort' || effortLeaving) && (
                    <EffortSlider
                      tiers={efforts}
                      value={chat.effort}
                      modelLabel={chat.model ? modelDisplayName(models, chat.model, chat.harness) : null}
                      leaving={effortLeaving}
                      opener={picker?.opener}
                      fast={Boolean(chat.fast)}
                      fastSupported={canChange.fast && harness?.fast_supported === true}
                      onEffort={(tier) => saveChatOptions({ effort: tier })}
                      onFast={() => saveChatOptions({ fast: !chat.fast })}
                      onPickModel={canChange.model ? () => togglePicker('model')() : null}
                      onClose={leaveEffort}
                    />
                  )}
                </div>
              )}
              {customEndpoints && (chat.endpoint_id || endpoints.length > 0) && (
                canSwitchEndpoint ? (
                  <button
                    type="button"
                    className="nc-meta"
                    onClick={togglePicker('endpoint')}
                    aria-haspopup="listbox"
                    aria-expanded={picker?.kind === 'endpoint'}
                    data-picker="endpoint"
                    title="Which model server this chat runs through - lands when the chat next starts"
                  >
                    {chatEndpointName ?? (defaultEndpoint ? `Default (${defaultEndpoint.name})` : 'App provider')}
                  </button>
                ) : (
                  chatEndpointName && (
                    <span className="nc-meta nc-static" title="The model server this chat runs through">
                      {chatEndpointName}
                    </span>
                  )
                )
              )}
              {picker?.kind === 'endpoint' && canSwitchEndpoint && (
                <PickerMenu
                  label="Endpoint"
                  portal
                  searchPlaceholder="Search endpoints"
                  items={[
                    {
                      id: '',
                      name: defaultEndpoint ? `App default (${defaultEndpoint.name})` : 'App provider',
                    },
                    ...endpoints.filter((e) => e.enabled).map((e) => ({ id: e.id, name: e.name })),
                  ]}
                  groups={null}
                  selectedId={chat.endpoint_id ?? ''}
                  onChoose={(id) => changeEndpoint(id)}
                  {...composerMenu}
                  footer={
                    <button
                      type="button"
                      onClick={() => {
                        setPicker(null)
                        setManageModels(true)
                      }}
                    >
                      Manage models…
                    </button>
                  }
                />
              )}
            </div>
            {compactControls && <ComposerOptions items={[
              { label: `Model: ${chat.model ? modelDisplayName(models, chat.model, chat.harness) : 'App default'}`, disabled: !canChange.model, onSelect: togglePicker('model') },
              ...(canChange.effort && efforts.length ? [{ label: `Effort: ${chat.effort ? effortLabel(chat.effort) : 'App default'}`, onSelect: toggleEffort }] : []),
              ...(permissionItems.length ? [{ label: `${permissionTitle}: ${permissionLabel}`, disabled: !canPickPermission, onSelect: togglePicker('permission') }] : []),
              ...(canSwitchEndpoint ? [{ label: 'Model provider', onSelect: togglePicker('endpoint') }] : []),
            ]} />}
            <div className="nc-send-group">
              {/* The buttons plugins add to the composer (dictation's
                  microphone, say), dimmed while the chat can't take text. A
                  project's plugin shows only in its project's chats. */}
              {allowsIntegrations(appsOnExecutor) && (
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
              {permissionItems.length > 0 && (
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
                    <span className="nc-control-label">{permissionLabel}</span>
                    <CaretDown className="nc-picker-caret" size={13} aria-hidden="true" />
                  </span>
                </button>
              )}
              {picker?.kind === 'permission' && (
                <PickerMenu
                  label={permissionTitle}
                  portal
                  wide
                  align="end"
                  hideSearch
                  items={permissionItems.map((item) => ({
                    ...item,
                    disabled: !canPickPermission,
                  }))}
                  groups={null}
                  selectedId={resolvedPermission ?? defaultPermission ?? ''}
                  onChoose={changePermission}
                  note="Applies to the next prompt. A reply already in progress keeps its current permission."
                  {...composerMenu}
                  renderSubline={(item) =>
                    item.id === defaultPermission ? (
                      <span className="nc-item-sub">
                        {harnessText} runs this by default
                      </span>
                    ) : null
                  }
                />
              )}
              {/* The ring renders wherever usage is known - the composer's
                  one live element; a claude chat carries it from its first
                  breath at zero. Codex reports its window too; claude
                  reports usage only, so the fill rides a nominal window
                  and the card says so. */}
              {(chat.context?.used != null || chat.harness === 'claude') && (
                <ComponentBoundary label="Context usage" fallback={null}>
                  <ContextRing
                  used={chat.context?.used ?? 0}
                  window={chat.context?.window ?? (chat.harness === 'claude' ? 200_000 : 0)}
                    nominal={chat.context?.window == null}
                  />
                </ComponentBoundary>
              )}
              <ChatSendActions
                runAction={runAction}
                showSend={showSend}
                canSend={canSend}
                sendLabel={delivery.send === 'queue' ? 'Queue message' : 'Send message'}
                sendHint={bound || (delivery.send === 'dismiss' ? 'Send now and dismiss the question'
                  : turnOpen ? `Queue (Enter) - ${hintSteer(steerLabel)}` : 'Send')}
                onSend={send}
                onInterrupt={interruptReply}
              />
            </div>
          </div>
        </div>
        {bound && <p className="nc-bound" role="status">{bound}</p>}
        {(error || connection.state === 'error') && (
          <p className="cv-error-line">{error ?? connection.error}</p>
        )}
        {runError && <p className="cv-error-line pv" role="alert">{runError}</p>}
        {slashNote && !error && <p className="cv-error-line cv-note-line">{slashNote}</p>}
        {slashDialog === 'help' && <HelpModal app={harnessText} own={ownCommands({ inChat: true, cloud: cloudReady })} commands={menus.commands} onClose={() => setSlashDialog(null)} />}
        {slashDialog === 'status' && <StatusModal chat={chat} app={harnessText}
          device={where} modelLabel={modelDisplayName(models, chat.model, chat.harness)}
          permissionLabel={permissionValue ? permissionModeLabel(permissionWords, permissionValue) : null}
          onClose={() => setSlashDialog(null)} />}
        {managingHarnesses && !paired && createPortal(
          <HarnessManagerModal
            web={web}
            initialDeviceId={elsewhere ? chat.executor : null}
            initialHarnessId={typeof managingHarnesses === 'string' ? managingHarnesses : null}
            onClose={() => {
              setManagingHarnesses(false)
              accountState.refresh()
              if (elsewhere) setAppAttempt((attempt) => attempt + 1)
            }}
          />, document.body
        )}
        {manageModels && createPortal(
          <EndpointManagerModal
            harness={chat.harness}
            deviceId={elsewhere ? chat.executor : null}
            where={elsewhere ? where : 'this computer'}
            onClose={() => setManageModels(false)}
            onChanged={reloadEndpoints}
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
        {!paired && canvasOpen && (
          <ArtifactPanel
            open={canvasOpen}
            sessionId={chat.id}
            botId={activeBotId}
            onClose={() => setCanvasOpen(false)}
            onSendToBot={(note) => {
              setText((draft) => (draft.trim() ? `${draft}\n\n${note}` : note))
              requestAnimationFrame(() => inputRef.current?.focus())
            }}
          />
        )}
        {!paired && (
          <SideChatDrawer
            open={sideChatOpen}
            chat={chat}
            anchor={sideAnchor}
            initialQuestion={sideQuestion}
            onClearAnchor={() => setSideAnchor(null)}
            onSendToMain={(takeaway) => {
              setText((draft) => mergeTakeawayIntoDraft(draft, takeaway))
              requestAnimationFrame(() => inputRef.current?.focus())
            }}
            onClose={() => {
              setSideChatOpen(false)
              setSideQuestion('')
            }}
          />
        )}
      </div>
    </div>
  )
}
