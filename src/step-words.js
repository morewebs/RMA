// How the agent's work reads in the conversation: one plain sentence per
// group of steps, and one short line per step, the way a person would
// report what they did ("Read chatview.css", "Ran npm test"). A step that
// carries the agent's own description (Claude's command runs do) reads as
// that description, turned into "Reading ..." while it runs and "Read ..."
// once it is done. Everything here is pure, so the wording is tested
// without a harness.

import { browserTool, isBrowserTool } from './browser-tools.js'
import { commandSummary, isCommandRun } from './command-card.js'
import { isFileChangeTool } from './file-change-card.js'
import { isTeamTool } from './team.js'
import { isArtifactTool, isShowTool } from './chat-shown.js'

const READ = new Set(['read', 'read_file', 'readfile', 'view', 'view_file', 'open_file', 'view_image', 'cat'])
const SEARCH = new Set(['grep', 'search', 'search_files', 'codebase_search', 'rg', 'ripgrep', 'search_code', 'grep_search'])
const LIST = new Set(['glob', 'find', 'find_files', 'ls', 'list', 'list_dir', 'list_files', 'list_directory', 'file_search'])
const FETCH = new Set(['webfetch', 'web_fetch', 'fetch', 'read_url', 'fetch_url', 'read_url_content'])
const WEB_SEARCH = new Set(['websearch', 'web_search', 'google_search', 'search_web'])
const PLAN = new Set(['todowrite', 'todo_write', 'todoread', 'todo_read', 'todo', 'update_plan', 'write_todos'])
const AGENT = new Set(['task', 'agent', 'subagent', 'spawn_agent'])
const SHELL = new Set(['bash', 'shell', 'commandexecution', 'run_shell_command', 'exec_command', 'powershell', 'terminal', 'run_command'])

const baseName = (path) => String(path).replace(/[\\/]+$/, '').split(/[\\/]/).pop() || String(path)

function hostOf(url) {
  try {
    return new URL(url).host
  } catch {
    return null
  }
}

function clip(text, max = 60) {
  const line = String(text).split('\n')[0].trim().replace(/\s+/g, ' ')
  return line.length <= max ? line : `${line.slice(0, max - 1).trimEnd()}…`
}

function pathOf(input) {
  const path = input?.file_path ?? input?.path ?? input?.filePath ?? input?.TargetFile ?? input?.target_file
  return typeof path === 'string' && path ? path : null
}

/// What kind of step a tool call is, and what it acted on. Shape first
/// (every harness's shell carries `command`), then the tool's own name.
export function stepKind(tool) {
  const name = typeof tool?.name === 'string' ? tool.name : ''
  const input = tool?.input && typeof tool.input === 'object' ? tool.input : {}
  const bare = name.toLowerCase()
  if (isBrowserTool(name)) return { kind: 'browser', target: browserTool(name, input).label }
  if (isTeamTool(name)) return { kind: 'team' }
  if (isShowTool(name)) return { kind: 'show', target: pathOf(input) ? baseName(pathOf(input)) : null }
  if (isArtifactTool(name)) return { kind: 'artifact', made: isArtifactTool(name) === 'create' }
  if (bare === 'image_generation') return { kind: 'image' }
  if (name.startsWith('mcp__')) {
    const [, server, ...rest] = name.split('__')
    return { kind: 'mcp', server: server || 'a server', target: rest.join('__') || null }
  }
  if (isFileChangeTool(tool ?? {})) {
    const path = pathOf(input) ?? (Array.isArray(input.changes) ? input.changes.find((c) => typeof c?.path === 'string')?.path : null)
    const files = Array.isArray(input.changes) ? input.changes.filter((c) => typeof c?.path === 'string').length : 1
    const writes = typeof input.content === 'string' || typeof input.CodeContent === 'string'
    return { kind: writes ? 'write' : 'edit', target: path ? baseName(path) : null, files: Math.max(files, 1) }
  }
  if (isCommandRun(input) || SHELL.has(bare)) {
    return { kind: 'command', target: typeof input.command === 'string' ? commandSummary(input.command, 56) || null : null }
  }
  if (READ.has(bare)) return { kind: 'read', target: pathOf(input) ? baseName(pathOf(input)) : null }
  if (SEARCH.has(bare)) {
    const pattern = input.pattern ?? input.query ?? input.regex
    return { kind: 'search', target: typeof pattern === 'string' && pattern ? clip(pattern, 40) : null }
  }
  if (LIST.has(bare)) {
    const where = input.pattern ?? pathOf(input)
    return { kind: 'list', target: typeof where === 'string' && where ? clip(where, 40) : null }
  }
  if (FETCH.has(bare)) return { kind: 'fetch', target: typeof input.url === 'string' ? hostOf(input.url) ?? clip(input.url, 40) : null }
  if (WEB_SEARCH.has(bare)) return { kind: 'web', target: typeof input.query === 'string' ? clip(input.query, 48) : null }
  if (PLAN.has(bare)) return { kind: 'plan' }
  if (AGENT.has(bare)) return { kind: 'agent' }
  if (bare === 'skill') return { kind: 'skill', target: typeof (input.name ?? input.id ?? input.skill) === 'string' ? (input.name ?? input.id ?? input.skill) : null }
  return { kind: 'other', target: name || 'a tool' }
}

// ── the agent's own description, in the right tense ──

// The verbs a description starts with. Only these are turned: "Git status"
// must not become "Gitting status".
const VERBS = new Set(('add analyze append apply assert attach audit benchmark build bump call capture check clean clear click '
  + 'clone close collect commit compare compile compute confirm convert copy count create debug decode delete deploy describe '
  + 'detect diff disable download drive drop dump edit enable encrypt ensure examine exercise explore export extract fetch filter '
  + 'find fix format gather generate get grep hash identify import insert inspect install kill launch link lint list load locate '
  + 'look make map measure merge monitor mount move navigate note open outline parse patch pin ping poll prepare preview print '
  + 'probe publish pull push query read rebuild record refresh register reload remove rename render replace request rerun reset '
  + 'restart restore retry revert review rewrite run sample save scan scrape search seed send serve set show simulate size skim '
  + 'sort split spot stage start stash stop summarize swap switch sync tag tail take test trace track trim try tweak type unpack '
  + 'unzip update upgrade upload use validate verify view wait walk watch wrap write zip').split(' '))
const PAST = {
  build: 'built', find: 'found', get: 'got', make: 'made', put: 'put', read: 'read', rebuild: 'rebuilt', rerun: 'reran',
  rewrite: 'rewrote', run: 'ran', send: 'sent', set: 'set', show: 'showed', split: 'split', take: 'took', write: 'wrote',
}
const DOUBLE = new Set(['drop', 'map', 'pin', 'plan', 'rerun', 'run', 'scan', 'set', 'ship', 'skim', 'spot', 'stop', 'swap', 'tag', 'trim', 'wrap', 'zip', 'get', 'put'])

function gerund(verb) {
  if (verb.endsWith('ie')) return `${verb.slice(0, -2)}ying`
  if (verb.endsWith('e') && !/(ee|ye|oe)$/.test(verb)) return `${verb.slice(0, -1)}ing`
  if (DOUBLE.has(verb)) return `${verb}${verb.at(-1)}ing`
  return `${verb}ing`
}

function past(verb) {
  if (PAST[verb]) return PAST[verb]
  if (verb.endsWith('e')) return `${verb}d`
  if (/[^aeiou]y$/.test(verb)) return `${verb.slice(0, -1)}ied`
  if (DOUBLE.has(verb)) return `${verb}${verb.at(-1)}ed`
  return `${verb}ed`
}

/// "Read the logs" while it runs is "Reading the logs", once done "Read the
/// logs". A description that does not open with a known verb is left as
/// the agent wrote it.
export function tensed(description, live) {
  const text = String(description).trim()
  const match = /^([A-Za-z]+)(\b.*)$/s.exec(text)
  if (!match) return text
  const word = match[1].toLowerCase()
  if (!VERBS.has(word)) return text
  const turned = live ? gerund(word) : past(word)
  const cased = match[1][0] === match[1][0].toUpperCase() ? turned[0].toUpperCase() + turned.slice(1) : turned
  return cased + match[2]
}

function description(tool) {
  const text = tool?.input?.description
  return typeof text === 'string' && text.trim() ? clip(text, 90) : null
}

function subagentName(tool) {
  const path = tool?.input?.agentPath
  return typeof path === 'string' ? path.trim().replace(/^\/root\//, '') : ''
}

function mcpServerLabel(server) {
  return server === 'openremote' ? 'RMA' : server
}

function mcpLabel({ server, target }) {
  const label = mcpServerLabel(server)
  return target ? `${label}: ${target.replace(/_+/g, ' ')}` : label
}

/// One step's line: what it does while it runs (`live`), or what it did.
export function stepLine(tool, live = false) {
  const own = description(tool)
  if (own) return tensed(own, live)
  const step = stepKind(tool)
  const t = step.target
  switch (step.kind) {
    case 'command': return t ? `${live ? 'Running' : 'Ran'} ${t}` : live ? 'Running a command' : 'Ran a command'
    case 'read': return t ? `${live ? 'Reading' : 'Read'} ${t}` : live ? 'Reading a file' : 'Read a file'
    case 'edit': return t ? `${live ? 'Editing' : 'Edited'} ${t}` : live ? 'Editing a file' : 'Edited a file'
    case 'write': return t ? `${live ? 'Writing' : 'Wrote'} ${t}` : live ? 'Writing a file' : 'Wrote a file'
    case 'search': return t ? `${live ? 'Searching' : 'Searched'} for ${t}` : live ? 'Searching code' : 'Searched code'
    case 'list': return t ? `${live ? 'Finding' : 'Found'} ${t}` : live ? 'Listing files' : 'Listed files'
    case 'fetch': return t ? `${live ? 'Fetching' : 'Fetched'} ${t}` : live ? 'Fetching a page' : 'Fetched a page'
    case 'web': return t ? `${live ? 'Searching' : 'Searched'} the web for ${t}` : live ? 'Searching the web' : 'Searched the web'
    case 'plan': return live ? 'Updating the plan' : 'Updated the plan'
    case 'agent': {
      const name = subagentName(tool)
      if (name) return `${live ? 'Starting' : 'Started'} subagent ${name}`
      return live ? 'Running an agent' : 'Ran an agent'
    }
    case 'skill': return t ? `${live ? 'Loading' : 'Loaded'} the ${t} skill` : live ? 'Loading a skill' : 'Loaded a skill'
    case 'browser': return t
    case 'show': return t ? `${live ? 'Showing' : 'Showed'} ${t}` : live ? 'Showing you something' : 'Showed you something'
    case 'artifact': return step.made ? `${live ? 'Making' : 'Made'} an artifact` : `${live ? 'Changing' : 'Changed'} an artifact`
    case 'image': return live ? 'Making a picture' : 'Made a picture'
    case 'team': return live ? 'Working with agents' : 'Worked with agents'
    case 'mcp': return `${live ? 'Using' : 'Used'} ${mcpLabel(step)}`
    default: return `${live ? 'Using' : 'Used'} ${t}`
  }
}

// What a step is called before it has run, for the kinds that name no target.
const HELD = {
  command: 'A command', read: 'A file', edit: 'A file change', write: 'A file change', search: 'A code search',
  list: 'A file listing', fetch: 'A page', web: 'A web search', plan: 'The plan', agent: 'An agent', skill: 'A skill',
  team: 'Agents', show: 'Something to show', image: 'A picture', artifact: 'An artifact',
}

/// One step's line while it has not run: it waits for a decision, or the
/// decision refused it. It is named for what it would do (the agent's own
/// description as written, the command, the file), never as something done.
export function heldLine(tool) {
  const own = description(tool)
  if (own) return own
  const step = stepKind(tool)
  if (step.kind === 'mcp') return mcpLabel(step)
  return step.target ?? HELD[step.kind] ?? stepLine(tool)
}

const isHeld = (tool) => tool.approval === 'waiting' || tool.approval === 'denied'

// "a command", "2 file changes", or "2 steps" for calls of different kinds.
function heldCount(tools) {
  const words = new Set(tools.map((tool) => {
    const { kind } = stepKind(tool)
    return kind === 'command' ? 'command' : kind === 'edit' || kind === 'write' ? 'file change' : 'step'
  }))
  const word = words.size === 1 ? [...words][0] : 'step'
  return tools.length === 1 ? `a ${word}` : `${tools.length} ${word}s`
}

const times = (n) => (n === 1 ? '' : ` ${n} times`)
const files = (n) => (n <= 1 ? 'a file' : `${n} files`)

/// One sentence for a finished group of steps: "Searched code, read
/// health.py, ran 2 commands and 3 more actions, 1 failed". Steps of a
/// kind share a phrase, in the order the kind first appeared.
///
/// A call that waits for the person's decision, or that the decision refused
/// (`approval`), did nothing: it is left out of what was done and counted on
/// its own, "1 waiting for your decision" or "1 denied", never as stopped or
/// failed. A group of nothing else says just that: "A command was denied".
///
/// While the turn goes on (`atWork`), a call without a result still runs.
export function groupSentence(tools, atWork = false) {
  if (tools[0]?.name === 'spawn_agent') {
    const name = subagentName(tools[0])
    const label = name ? `Subagent: ${name}` : 'Subagent'
    return tools[0].state === 'failed' ? `${label} failed to start` : label
  }
  const order = []
  const groups = new Map()
  const done = tools.filter((tool) => !isHeld(tool))
  for (const tool of done) {
    const step = stepKind(tool)
    const key = step.kind === 'mcp' ? `mcp:${step.server}` : step.kind === 'other' ? `other:${step.target}` : step.kind
    if (!groups.has(key)) {
      groups.set(key, { step, count: 0, targets: new Set(), files: 0 })
      order.push(key)
    }
    const group = groups.get(key)
    group.count += 1
    group.files += step.files ?? 1
    if (step.target) group.targets.add(step.target)
  }
  const phrase = ({ step, count, targets, files: edited }) => {
    const only = targets.size === 1 ? [...targets][0] : null
    switch (step.kind) {
      case 'command': return count === 1 ? 'ran a command' : `ran ${count} commands`
      case 'read': return only ? `read ${only}` : `read ${files(targets.size)}`
      case 'edit': return only ? `edited ${only}` : `edited ${files(Math.max(targets.size, edited))}`
      case 'write': return only ? `wrote ${only}` : `wrote ${files(targets.size)}`
      case 'search': return 'searched code'
      case 'list': return 'listed files'
      case 'fetch': return count === 1 ? 'fetched a page' : `fetched ${count} pages`
      case 'web': return 'searched the web'
      case 'plan': return 'updated the plan'
      case 'agent': return count === 1 ? 'ran an agent' : `ran ${count} agents`
      case 'skill': return count === 1 ? 'loaded a skill' : `loaded ${count} skills`
      case 'browser': return `used the browser${times(count)}`
      case 'team': return 'worked with agents'
      case 'show': return 'showed you something'
      case 'artifact': return count === 1 ? 'worked on an artifact' : `worked on artifacts ${count} times`
      case 'image': return count === 1 ? 'made a picture' : `made ${count} pictures`
      case 'mcp': return `used ${mcpServerLabel(step.server)}${times(count)}`
      default: return `used ${step.target}${times(count)}`
    }
  }
  const phrases = order.map((key) => phrase(groups.get(key)))
  let text = phrases.slice(0, 3).join(', ')
  if (phrases.length > 3) {
    const rest = order.slice(3).reduce((sum, key) => sum + groups.get(key).count, 0)
    text += ` and ${rest} more ${rest === 1 ? 'action' : 'actions'}`
  }
  const failed = done.filter((tool) => tool.state === 'failed').length
  const open = done.filter((tool) => tool.result == null && tool.state !== 'failed').length
  if (failed) text += `, ${failed} failed`
  if (open && atWork) text += open === done.length ? ', still running' : `, ${open} still running`
  else if (open) text += `, ${open} stopped`
  const denied = tools.filter((tool) => tool.approval === 'denied')
  const waiting = tools.filter((tool) => tool.approval === 'waiting')
  if (text) {
    if (denied.length) text += `, ${denied.length} denied`
    if (waiting.length) text += `, ${waiting.length} waiting for your decision`
  } else if (denied.length) {
    text = `${heldCount(denied)} ${denied.length === 1 ? 'was' : 'were'} denied`
    if (waiting.length) text += `, ${waiting.length} waiting for your decision`
  } else if (waiting.length) {
    text = `${heldCount(waiting)} ${waiting.length === 1 ? 'is' : 'are'} waiting for your decision`
  }
  return text ? text[0].toUpperCase() + text.slice(1) : ''
}

/// "12s", "2m 38s", "1h 4m": the live line's timer.
export function elapsedLabel(ms) {
  const s = Math.max(0, Math.floor(ms / 1000))
  if (s < 60) return `${s}s`
  if (s < 3600) return `${Math.floor(s / 60)}m ${s % 60}s`
  return `${Math.floor(s / 3600)}h ${Math.floor((s % 3600) / 60)}m`
}
