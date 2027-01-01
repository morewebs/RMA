// Keep the conversation readable without dropping the record of the work.
// Live updates and decisions stay in place. Completed background work can
// be opened without making the next reply harder to find.

import { browserTool, foldsResult, isBrowserTool } from './browser-tools.js'
import { commandSummary, isCommandRun, shellInner } from './command-card.js'
import { isFileChangeTool } from './file-change-card.js'
import { repairMojibake } from './text-repair.js'
import { canonical } from './status-words.js'
import { chatQuestion } from './chat-question.js'
import { cardPlacer, cardsOf, isArtifactTool, isShowTool } from './chat-shown.js'

/// Codex names its shell tool after the protocol item it comes from. A person
/// reads that step as the command it ran, never as the protocol's word.
const isCommandExecution = (tool) => tool?.name === 'commandExecution'

/// How one tool call reads in that row. The browser's tools say what they did to a page
/// ("Browser · read page") rather than the MCP name they arrive under, which is the one
/// place a person meets the agent's browser work.
export function toolLabel(tool) {
  if (isCommandExecution(tool)) return 'Ran'
  if (!isBrowserTool(tool?.name)) return tool?.name
  return browserTool(tool.name, tool.input).label
}

// Claude records both a permission callback and its tool call. Only
// hide the raw tool when the same turn has the actual question card.
function withoutQuestionCalls(items) {
  const questionCalls = new Set(items.filter((item) =>
    item.kind === 'decision' && item.toolName === 'AskUserQuestion' && chatQuestion(item),
  ).map((item) => `${item.turn}|${JSON.stringify(item.input)}`))
  if (!questionCalls.size) return items
  return items.filter((item) => item.kind !== 'tool' || item.name !== 'AskUserQuestion'
    || !questionCalls.has(`${item.turn}|${JSON.stringify(item.input)}`))
}

// ── a call and the approval it waits for ──

// The words Apps use for a refusal (deny, decline, reject, cancel), wherever
// they sit in an answer's id or its label.
const REFUSAL = /\b(deny|denied|decline|declined|reject|rejected|refuse|refused|cancel|cancelled|canceled|abort|aborted)\b/
const plainWords = (text) => String(text ?? '').replace(/([a-z])([A-Z])/g, '$1 $2').replace(/[_-]+/g, ' ').toLowerCase()

/// Whether an approval was answered with a refusal. Each App words its
/// answers its own way and some make their ids up, so the chosen option is
/// read by its id and by its label.
export function deniedAnswer(decision) {
  if (!decision || decision.pending || decision.state !== 'answered' || decision.answeredChoice == null) return false
  const label = decision.options?.find((option) => option.id === decision.answeredChoice)?.label
  return REFUSAL.test(plainWords(decision.answeredChoice)) || REFUSAL.test(plainWords(label))
}

// Where an App's approval request names the call it is about.
const CALL_ID_KEYS = ['tool_use_id', 'toolUseId', 'itemId', 'item_id', 'callID', 'callId', 'call_id', 'toolCallId']

function requestCallId(request) {
  for (const holder of [request, request?.tool, request?.toolCall]) {
    if (!holder || typeof holder !== 'object') continue
    for (const key of CALL_ID_KEYS) {
      if (typeof holder[key] === 'string' && holder[key]) return holder[key]
    }
  }
  return null
}

/// What the approvals in a transcript say of the calls they are about: a
/// call is 'waiting' while its approval is pending and 'denied' once it was
/// refused. Returns tool id -> state; a call that was allowed, or needed no
/// approval, is not in it.
///
/// An approval finds its call in its own turn: by the call id its request
/// carries, else the call of that tool with the same input, else the nearest
/// call of that tool before it (or the first after, for a request that
/// landed before its call). A call that already came back fine is never
/// waiting or denied, and each approval takes a call of its own.
export function toolApprovals(items) {
  const states = new Map()
  const byTurn = new Map()
  const asks = []
  items.forEach((item, index) => {
    if (item.kind === 'tool') {
      const calls = byTurn.get(item.turn) ?? []
      calls.push({ item, index })
      byTurn.set(item.turn, calls)
    } else if (item.kind === 'decision' && item.decisionKind !== 'question' && !chatQuestion(item)) {
      asks.push({ ask: item, at: index })
    }
  })
  if (!asks.length) return states
  const taken = new Set()
  const sameInput = (a, b) => a != null && b != null && JSON.stringify(a) === JSON.stringify(b)
  for (const { ask, at } of asks) {
    const state = ask.pending ? 'waiting' : deniedAnswer(ask) ? 'denied' : null
    const fits = ({ item }) => !taken.has(item.id) && (
      state === 'waiting' ? item.result == null
        : state === 'denied' ? item.result == null || item.state === 'failed'
          : true
    )
    const open = (byTurn.get(ask.turn) ?? []).filter(fits)
    const callId = requestCallId(ask.request)
    const named = open.filter(({ item }) => item.name === ask.toolName)
    const found = (callId ? open.find(({ item }) => item.callId === callId) : null)
      ?? named.find(({ item }) => sameInput(item.input, ask.input))
      ?? named.findLast(({ index }) => index < at)
      ?? named[0]
    if (!found) continue
    taken.add(found.item.id)
    if (state) states.set(found.item.id, state)
  }
  return states
}

// The same items, each call carrying its approval state (`approval`) where
// it has one. The stored items are left as they are.
function withApprovals(items) {
  const states = toolApprovals(items)
  if (!states.size) return items
  return items.map((item) => (item.kind === 'tool' && states.has(item.id) ? { ...item, approval: states.get(item.id) } : item))
}

/// The conversation as the chat view shows it. Everything the agent says
/// stays in the thread; only its work folds. A run of tool calls, with the
/// thinking between them, becomes one work group that reads as a sentence
/// ("Read chatview.css, ran 2 commands") and opens to one row per step.
/// Thinking with no tool beside it keeps its own row. What a step put in
/// front of the user stands outside the group, right after it.
export function workRail(items) {
  const out = []
  const agents = new Map()
  let run = []
  const place = cardPlacer()
  const flush = () => {
    if (run.some((item) => item.kind === 'tool')) out.push({ kind: 'work', id: `work-${run[0].id}`, items: run })
    else out.push(...run)
    run = []
  }
  for (const item of withApprovals(withoutQuestionCalls(items))) {
    if (item.kind === 'tool' || item.kind === 'reasoning' || item.kind === 'reasoning-stream') {
      const cards = place(item)
      // The card says all there is to say of a `show` that worked, or of an
      // artifact made here.
      if (item.kind === 'tool' && item.name === 'spawn_agent') {
        // The spawn returns right away. Later steps belong with its named
        // row even when the chat has already replied or started another turn.
        flush()
        const group = { kind: 'work', id: `work-${item.id}`, subagent: true, items: [item] }
        out.push(group)
        if (item.callId) agents.set(item.callId, group)
      } else if (!cards.length || !(isShowTool(item.name) || isArtifactTool(item.name))) {
        // Keep orphan steps in view when the spawn predates the loaded history.
        const owner = agents.get(item.parentCallId)
        if (owner) owner.items.push(item)
        else run.push(item)
      }
      if (!cards.length) continue
      flush()
      // Things shown one after another stand together.
      if (out.at(-1)?.kind === 'shown') out.at(-1).cards.push(...cards)
      else out.push({ kind: 'shown', id: `shown-${item.id}`, cards })
    } else {
      flush()
      if (item.kind === 'message' && item.role === 'user') place(null)
      out.push(item)
    }
  }
  flush()
  return out
}

/// Project the transcript for reading without changing the stored items.
/// A prompt, decision, note, or attachment always keeps its own place.
export function quietRail(items, { status, lastIdlePromptId } = {}) {
  items = withApprovals(withoutQuestionCalls(items))
  if (status == null) return groupTools(items)
  const out = []
  let segment = []
  let canFold = false
  const lastPrompt = items.findLastIndex((item) => item.kind === 'message' && item.role === 'user')
  const state = canonical(status)
  const settled = state === 'idle' || (
    (state === 'failed' || state === 'stopped') && lastIdlePromptId != null && items[lastPrompt]?.id === lastIdlePromptId
  )
  const flush = () => {
    const lastWork = segment.findLastIndex((item) => item.kind === 'tool' || item.kind === 'reasoning')
    // A reply after the work is the only safe boundary in older logs. If
    // text is followed by unfinished activity, leave the whole sequence visible.
    const hasText = segment.some((item) => item.kind === 'message')
    if (canFold && lastWork !== -1 && (!hasText || lastWork < segment.length - 1)) {
      const work = segment.slice(0, lastWork + 1)
      out.push({ kind: 'activity', id: `activity-${work[0].id}`, items: groupTools(work) })
      out.push(...segment.slice(lastWork + 1))
    } else {
      out.push(...groupTools(segment))
    }
    segment = []
  }
  for (const [index, item] of items.entries()) {
    const background = (item.kind === 'tool' && !cardsOf(item).length) || item.kind === 'reasoning'
      || (item.kind === 'message' && item.role === 'agent' && !item.images?.length)
    if (background) {
      if (!segment.length) canFold = index < lastPrompt || settled
      segment.push(item)
    } else {
      flush()
      out.push(item)
    }
  }
  flush()
  return out
}

function groupTools(items) {
  const out = []
  let work = null
  const flush = () => {
    if (!work) return
    out.push(work)
    work = null
  }
  for (const item of items) {
    if (item.kind === 'tool') {
      if (!work) work = { kind: 'work', id: `work-${item.id}`, items: [] }
      work.items.push(item)
      continue
    }
    flush()
    out.push(item)
  }
  flush()
  return out
}

/// Summarize collapsed work from what actually happened, without reading
/// command output or pretending the event log reports elapsed time.
export function activitySummary(items) {
  let commands = 0
  let edits = 0
  let actions = 0
  let updates = 0
  let failures = 0
  for (const item of items) {
    if (item.kind === 'message') updates++
    if (item.kind !== 'work') continue
    for (const tool of item.items) {
      if (isCommandExecution(tool)) commands++
      else if (isFileChangeTool(tool)) edits++
      else actions++
      // A call the person refused came back as an error, but nothing failed.
      if (tool.state === 'failed' && tool.approval !== 'denied') failures++
    }
  }
  const parts = [[commands, 'command'], [edits, 'file change'], [actions, 'action'], [updates, 'update']]
    .filter(([count]) => count > 0)
    .map(([count, word]) => `${count} ${word}${count === 1 ? '' : 's'}`)
  return { label: parts.join(', ') || 'Thinking', failures }
}

/// One line for a work row. Live names the step that is running. A
/// finished row names up to three tools, or counts them.
export function workLabel(items, live) {
  const tools = items.filter((item) => item.kind === 'tool')
  if (live) {
    const running = tools.find((item) => item.result == null)
    if (running && isCommandExecution(running)) {
      const what = commandSummary(running.input?.command, 56)
      return what ? `Running ${what}` : 'Running a command'
    }
    if (running) return toolLabel(running)
    return 'Working'
  }
  const names = []
  let commands = 0
  for (const tool of tools) {
    if (isCommandExecution(tool)) {
      commands += 1
      continue
    }
    const name = toolLabel(tool)
    if (!names.includes(name)) names.push(name)
  }
  if (commands > 0) names.unshift(commands === 1 ? 'Ran a command' : `Ran ${commands} commands`)
  if (names.length <= 3) return names.join(', ')
  return `${tools.length} steps`
}

/// What one step shows in an opened work row: its name, a one-line hint,
/// the browser's facts in words (what it acted on, where, what it typed or
/// ran - which replace the hint), and its output, which a page read as
/// text (the browser's snapshot) keeps folded until asked for.
export function workStep(item) {
  const browser = isBrowserTool(item?.name) ? browserTool(item.name, item.input) : null
  // A command's output is what the shell printed, and a Windows shell prints a
  // UTF-8 file's words through the wrong code page. Put them back for display,
  // and keep the text as received for the person who wants it.
  const fixed = isCommandRun(item?.input) && typeof item?.result === 'string' ? repairMojibake(item.result) : null
  return {
    label: toolLabel(item),
    hint: browser ? null : toolHint(item),
    browser,
    out: fixed?.repaired ? fixed.text : (item?.result ?? null),
    received: fixed?.repaired ? item.result : null,
    repaired: Boolean(fixed?.repaired),
    fold: Boolean(browser) && foldsResult(item.name),
  }
}

export function workIsLive(items, running) {
  return running && (items.some((item) => item.kind === 'tool' && item.result == null)
    || items.at(-1)?.kind === 'reasoning-stream')
}

export function reasoningLabel({ live, tokens, durationMs }) {
  if (live) {
    if (!Number.isInteger(tokens) || tokens <= 0) return 'Thinking...'
    return `Thinking... \u00b7 ${tokens.toLocaleString()} ${tokens === 1 ? 'token' : 'tokens'}`
  }
  if (!Number.isFinite(durationMs) || durationMs <= 0) return 'Thought'
  const seconds = Math.floor(durationMs / 1000)
  if (seconds < 60) return `Thought for ${seconds}s`
  return `Thought for ${Math.floor(seconds / 60)}m ${seconds % 60}s`
}


// Put the activity on one live work row or at the end of the rail. A reply
// already has the reader's attention, as does an unanswered question. Most
// replies end the turn; one that does not (agents work on in the background)
// is followed by a line after a while.
export function railActivity(items, status, { reachable = true } = {}) {
  const phase = canonical(status)
  if (!reachable || !['starting', 'working'].includes(phase) || items.some((item) =>
    item.kind === 'decision' && item.pending && item.request?.openremote_nonblocking_question !== true,
  )) return null
  let promptId = ''
  let hasReply = false
  let replyId = ''
  let workId = null
  let reasoningId = null
  let pastWork = false
  for (let i = items.length - 1; i >= 0; i--) {
    const item = items[i]
    // An interrupted tool can be left without a result in the transcript.
    // It should not light up again when the next prompt starts running.
    if (item.kind === 'message' && item.role === 'user') {
      promptId = item.id ?? ''
      break
    }
    if (item.kind === 'stream') return null
    if (item.kind === 'message' && item.role === 'agent') {
      hasReply = true
      replyId ||= item.id ?? ''
    }
    if (hasReply || reasoningId != null || workId != null) continue
    if (item.kind === 'work' && !item.subagent) {
      pastWork = true
      // The last group of the turn stays the live line between its steps,
      // the way a person keeps talking while they look for the next thing.
      if (workIsLive(item.items, true) || i === items.length - 1) workId = item.id
    } else if (item.kind === 'reasoning-stream' && !pastWork) {
      reasoningId = item.id
    }
  }
  if (workId != null) return { workId }
  if (phase === 'starting') return { label: 'Starting the App', waitKey: 'starting' }
  if (hasReply && reasoningId == null) return { label: 'Still working', waitKey: `after-${replyId}`, later: true }
  // One plain word while the App works out its first step or its reply.
  const wait = { label: 'Thinking', waitKey: `reply-${promptId}` }
  return reasoningId == null ? wait : { ...wait, reasoningId }
}

/// The groups whose unfinished steps still run: those of the turn the App is
/// working on. An agent works on while the App talks, so a step without a
/// result is not a stopped one until the turn is over.
export function groupsAtWork(items, status, { reachable = true } = {}) {
  if (!reachable || !['starting', 'working', 'waiting'].includes(canonical(status))) return new Set()
  const prompt = items.findLastIndex((item) => item.kind === 'message' && item.role === 'user')
  return new Set(items.slice(prompt + 1).filter((item) => item.kind === 'work').map((item) => item.id))
}

/// One short hint for an expanded step. Never the JSON body.
export function toolHint(item) {
  const input = item.input
  if (!input || typeof input !== 'object') return null
  if (item.name === 'spawn_agent') {
    return [input.agentPath, input.model, input.reasoningEffort, input.prompt]
      .filter(value => typeof value === 'string' && value.trim()).join(' · ') || null
  }
  if (typeof input.url === 'string') return urlLabel(input.url)
  if (typeof input.file_path === 'string') return input.file_path
  if (typeof input.command === 'string') return shellInner(input.command)
  if (typeof input.id === 'string' && input.id.length < 80) return input.id
  if (typeof input.query === 'string') return clip(input.query)
  if (typeof input.code === 'string') return clip(input.code)
  return null
}

function urlLabel(href) {
  try {
    const url = new URL(href)
    const path = url.pathname === '/' ? '' : url.pathname
    return `${url.host}${path}`
  } catch {
    return href
  }
}

function clip(text) {
  const line = text.split('\n')[0].trim()
  if (line.length <= 72) return line
  return `${line.slice(0, 71)}…`
}
