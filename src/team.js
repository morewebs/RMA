// Agent teams, as the console reads them. A team is a tree of ordinary
// chats: a worker is a chat whose session carries a `parent` (the chat that
// started it, its depth below the user's own chat, the first words of its
// brief). Everything here is derived from the session list the console
// already polls - nothing about a team is stored on this side. Pure, so it
// is tested without a DOM.

import { harnessName } from './harness-names.js'

const TOOL = 'mcp__openremote__agents_'
const SCHEMA_TOOL = 'mcp__openremote__rma_tool_schema'

/** A chat's alive states: a process is attached, even between turns. */
export const ALIVE = ['starting', 'working', 'waiting', 'idle']

export function isTeamTool(name) {
  return typeof name === 'string' && (name.startsWith(TOOL) || name === SCHEMA_TOOL)
}

/** Results that fold by default: a worker's whole transcript or diff runs long. */
export function foldsTeamResult(name, input) {
  if (name === `${TOOL}read` || name === `${TOOL}wait` || name === SCHEMA_TOOL) return true
  if (name === `${TOOL}query` && input && typeof input === 'object') {
    return input.action === 'read' || input.action === 'wait' || input.action === 'diff'
  }
  return false
}

/** The sessions started directly by a chat, in the order they were started. */
export function workersOf(sessions, chatId) {
  return (sessions ?? [])
    .filter((s) => s.parent?.chat === chatId)
    .sort((a, b) => (a.parent.spawned_at ?? 0) - (b.parent.spawned_at ?? 0))
}

/**
 * Everything under a chat, parents before their own workers, each with its
 * depth below the chat (a direct worker is 1). A loop in the links - which
 * the daemon never makes - ends where it closes.
 */
export function descendantsOf(sessions, chatId) {
  const out = []
  const seen = new Set([chatId])
  const walk = (id, depth) => {
    for (const worker of workersOf(sessions, id)) {
      if (seen.has(worker.id)) continue
      seen.add(worker.id)
      out.push({ session: worker, depth })
      walk(worker.id, depth + 1)
    }
  }
  walk(chatId, 1)
  return out
}

/** The chat that started this one, when it is on this list. */
export function leadOf(sessions, chat) {
  const id = chat?.parent?.chat
  return id ? ((sessions ?? []).find((s) => s.id === id) ?? null) : null
}

/** Whether a session has a process attached. */
export function isAlive(session) {
  return ALIVE.includes(session?.status)
}

// The dot language: waiting beats failed beats running.
const RANK = { waiting: 3, failed: 2, running: 1, starting: 1 }
// A session's status in the dot vocabulary the sidebar and the chat use.
const DOT = { working: 'running' }
const dotOf = (status) => DOT[status] ?? status

/**
 * What a lead's dot shows: the heaviest of its own status and its
 * workers' (all in the dot vocabulary - running, waiting, failed, idle,
 * stopped, starting): amber when anyone waits for the user, red when
 * something failed, green while something runs.
 */
export function rolledStatus(own, kids = []) {
  let best = own
  for (const status of kids) if ((RANK[status] ?? 0) > (RANK[best] ?? 0)) best = status
  return best
}

/**
 * The dot a chat wears for what is under it alone - none when nothing
 * under it needs a mark. Meant for the team bar's head.
 */
export function teamDot(sessions, chatId) {
  const best = rolledStatus(
    null,
    descendantsOf(sessions, chatId).map(({ session }) => dotOf(session.status)),
  )
  return RANK[best] ? best : null
}

/**
 * The machine a worker runs on when its lead runs on another one, else null.
 * A chat with no `executor` runs on this device.
 */
export function awayFromLead(worker, lead, thisDevice) {
  const at = (chat) => chat?.executor ?? thisDevice ?? null
  const there = at(worker)
  return there === at(lead) ? null : there
}

/** What a worker row says of its state, in the words an agent reads too. */
export function stateWord(status) {
  switch (status) {
    case 'starting':
    case 'working':
      return 'working'
    case 'waiting':
      return 'waiting for you'
    case 'idle':
      return 'idle'
    case 'failed':
      return 'failed'
    case 'stopped':
      return 'stopped'
    default:
      return status ?? ''
  }
}

const MINUTE = 60_000

/** How long since, as short as a column can say it: "4m". Null when unknown. */
export function shortAge(at, now = Date.now()) {
  if (!Number.isFinite(at) || at <= 0) return null
  const minutes = Math.floor(Math.max(0, now - at) / MINUTE)
  if (minutes < 1) return 'now'
  if (minutes < 60) return `${minutes}m`
  if (minutes < 24 * 60) return `${Math.floor(minutes / 60)}h`
  return `${Math.floor(minutes / (24 * 60))}d`
}

/**
 * What a worker's row says. A waiting worker says what it waits for, in its
 * own words when it asked a question (`own`, so privacy mode can blur them),
 * and `action` names the button that opens it there. Any other says its state,
 * and one that is not running since when (`age`).
 */
export function workerLine(session, now = Date.now()) {
  if (session?.status === 'waiting') {
    const { kind, text, count } = session.attention ?? {}
    const ask = { own: false, more: count > 1 ? count - 1 : 0, age: null }
    if (kind === 'question') return { ...ask, text: text || 'Has a question for you', own: Boolean(text), action: 'Answer' }
    if (kind === 'approval') return { ...ask, text: 'Needs your approval', action: 'Review' }
    return { ...ask, text: 'Waiting for you', action: 'Open' }
  }
  const word = stateWord(session?.status)
  const state = word.charAt(0).toUpperCase() + word.slice(1)
  const age = word === 'working' ? null : shortAge(session?.updated_at, now)
  const text = !age ? state : age === 'now' ? `${state} just now` : `${state} ${age} ago`
  return { text, own: false, action: null, more: 0, age }
}

/**
 * The order a team is shown in: whoever waits for the user first, longest
 * waiting first, and everyone else where the tree has them. `held` is the
 * order on screen to keep while somebody is using the list.
 */
export function rosterOrder(members, held = null) {
  const waits = ({ session }) => session.status === 'waiting'
  const since = ({ session }) => session.attention?.since ?? 0
  const order = [
    // Out of its place in the tree, a worker's indent would point at the wrong lead.
    ...members.filter(waits).sort((a, b) => since(a) - since(b)).map((member) => ({ ...member, depth: 1 })),
    ...members.filter((member) => !waits(member)),
  ]
  if (!held?.length) return order
  const place = new Map(held.map((id, i) => [id, i]))
  const at = ({ session }) => place.get(session.id) ?? held.length
  return order.sort((a, b) => at(a) - at(b))
}

/** How many of a chat's team are running a turn (working or waiting). */
export function runningCount(sessions, chatId) {
  return descendantsOf(sessions, chatId).filter(({ session }) =>
    ['starting', 'working', 'waiting'].includes(session.status),
  ).length
}

/** The one-line summary of a team: "2 working, 1 waiting for you". */
export function teamSummary(sessions, chatId) {
  const counts = {}
  for (const { session } of descendantsOf(sessions, chatId)) {
    const word = stateWord(session.status)
    counts[word] = (counts[word] ?? 0) + 1
  }
  const order = ['working', 'waiting for you', 'idle', 'failed', 'stopped']
  return order
    .filter((word) => counts[word])
    .map((word) => `${counts[word]} ${word}`)
    .join(', ')
}

/**
 * What the header's workers button says: how many there are, the Apps they run
 * on (each once, first started first), the heaviest dot, the summary, and the
 * workers waiting for the user. Null for a chat with no workers.
 */
export function teamGlance(sessions, chatId) {
  const members = descendantsOf(sessions, chatId).map(({ session }) => session)
  if (members.length === 0) return null
  return {
    count: members.length,
    apps: [...new Set(members.map((session) => session.harness).filter(Boolean))],
    dot: teamDot(sessions, chatId),
    summary: teamSummary(sessions, chatId),
    waiting: members.filter((session) => session.status === 'waiting'),
  }
}

/** A session's name as the team shows it. */
export function nameOf(session) {
  return session?.title?.trim() || 'A new task'
}

/**
 * What cleaning a worker's worktree would delete, when the daemon held the
 * clean back: changes it never committed, `commits` that no branch holds, and
 * the repositories `inside` it.
 */
export function discardCopy({ session, changes = 0, commits = 0, inside = [] }) {
  const name = nameOf(session)
  if (inside.length && !changes && !commits) {
    return `${name} has other Git repositories in its folder (${inside.join(', ')}). They may hold unsaved work, and cleaning deletes them.`
  }
  const also = inside.length ? ` Other Git repositories in its folder (${inside.join(', ')}) go too.` : ''
  const loose = commits === 1 ? '1 commit that is on no branch' : `${commits} commits that are on no branch`
  if (commits && !changes) {
    return `${name} has ${loose}. Cleaning deletes ${commits === 1 ? 'it' : 'them'} for good.${also}`
  }
  const what =
    changes === 1
      ? '1 change it never committed'
      : changes > 1
        ? `${changes} changes it never committed`
        : 'changes it never committed'
  if (commits) return `${name} has ${what}, and ${loose}. Cleaning deletes them all for good.${also}`
  const branch = session?.parent?.worktree_branch
  const kept = branch ? `branch ${branch} keeps` : 'its branch keeps'
  return `${name} has ${what}. Cleaning deletes them: ${kept} only what was committed.${also}`
}

/** An agent named by its id or the start of it, found on the list. */
export function findAgent(sessions, wanted) {
  const text = String(wanted ?? '').trim().replace(/^chat:/, '')
  if (!text) return null
  return (
    (sessions ?? []).find((s) => s.id === text) ??
    (text.length >= 6 ? (sessions ?? []).find((s) => s.id.startsWith(text)) : null) ??
    null
  )
}

const firstLine = (text) => String(text ?? '').trim().split('\n')[0].trim()

const cut = (text, n) => (text.length > n ? `${text.slice(0, n).trimEnd()}…` : text)

// Where a start puts its worker, as the agent named it. An id says nothing to a
// reader, so it is only "another machine".
function machineWords(machine) {
  const named = typeof machine === 'string' ? machine.trim() : ''
  if (!named || /^(local|this)$/i.test(named)) return ''
  return /^[0-9a-f]{8}-[0-9a-f-]{27}$/i.test(named) ? ' on another machine' : ` on ${cut(firstLine(named), 40)}`
}

/**
 * How a team tool call reads in a tool card or an approval: `{ label,
 * detail, mono }`. `ask` is the approval's tense ("Start a Codex worker")
 * against the card's ("Started a Codex worker"). `sessions` and `chatId`
 * (the chat that made the call) let it name the agents it mentions.
 * `result` is the call's output once it has landed.
 */
export function teamTool(name, input, { ask = false, sessions = [], chatId = null, result = null } = {}) {
  const args = input && typeof input === 'object' ? input : {}
  if (name === SCHEMA_TOOL) {
    const wanted = typeof args.name === 'string' ? args.name.trim() : ''
    return {
      label: wanted ? `Inspect ${wanted} schema` : 'Inspect tool schema',
      detail: null,
      mono: true,
    }
  }
  let verb = String(name).slice(TOOL.length)
  if ((verb === 'query' || verb === 'act') && typeof args.action === 'string' && args.action.trim()) {
    verb = args.action.trim()
  }
  const target = () => findAgent(sessions, args.agent)
  const who = () => (target() ? nameOf(target()) : 'a worker')
  const facts = { label: verb.replace(/_/g, ' '), detail: null, mono: false }
  switch (verb) {
    case 'harnesses':
      facts.label = ask ? 'Look up the harnesses' : 'Looked up the harnesses'
      break
    case 'machines':
      facts.label = ask ? 'Check available machines' : 'Checked available machines'
      break
    case 'spawn': {
      const harness = args.harness ? harnessName(args.harness) : 'a'
      const title = firstLine(args.title) || cut(firstLine(args.brief), 60)
      const wt = args.workspace === 'worktree' ? ' (worktree)' : ''
      const machine = machineWords(args.machine)
      facts.label = `${ask ? 'Start' : 'Started'} ${harness === 'a' ? 'a' : `a ${harness}`} worker${wt}${machine}${title ? `: ${title}` : ''}`
      if (typeof args.brief === 'string' && args.brief.trim()) facts.detail = args.brief.trim()
      break
    }
    case 'list':
      facts.label = ask ? 'Check the team' : 'Checked the team'
      break
    case 'read':
      facts.label = `Read ${who()}`
      if (Number.isFinite(args.tail)) facts.detail = `its last ${args.tail} message${args.tail === 1 ? '' : 's'}`
      break
    case 'diff':
      facts.label = `Inspect diff for ${who()}`
      if (args.stat) facts.detail = 'summary only'
      break
    case 'wait': {
      if (result && typeof result === 'string') {
        const from = [...result.matchAll(/Report from your worker "([^"]*)"/g)].map((m) => m[1])
        if (from.length) {
          facts.label = from.length === 1 ? `Report from ${from[0]}` : `Reports from ${from.slice(0, 2).join(' and ')}${from.length > 2 ? ` and ${from.length - 2} more` : ''}`
          break
        }
        if (/Note from your worker/.test(result)) {
          facts.label = 'A note from a worker'
          break
        }
      }
      const n = runningCount(sessions, chatId)
      facts.label = n > 0 ? `Waiting for ${n} worker${n === 1 ? '' : 's'}` : 'Waiting for workers'
      break
    }
    case 'report': {
      const lead = leadOf(sessions, sessions.find((s) => s.id === chatId))
      facts.label = lead ? `${ask ? 'Send a note to' : 'Note to'} ${nameOf(lead)}` : ask ? 'Send a note to the lead' : 'Note to the lead'
      if (typeof args.text === 'string' && args.text.trim()) facts.detail = args.text.trim()
      break
    }
    case 'message':
      facts.label = `${ask ? 'Message' : 'Message to'} ${who()}${args.mode === 'steer' ? ' (into its running turn)' : ''}`
      if (typeof args.text === 'string' && args.text.trim()) facts.detail = args.text.trim()
      break
    case 'interrupt':
      facts.label = `${ask ? 'Interrupt' : 'Interrupted'} ${who()}`
      break
    case 'resume':
      facts.label = `${ask ? 'Resume' : 'Resumed'} ${who()}`
      break
    case 'stop':
      facts.label = `${ask ? 'Stop' : 'Stopped'} ${who()}`
      break
    case 'stop_all':
      facts.label = ask ? 'Stop all workers' : 'Stopped all workers'
      break
    case 'clean':
      facts.label = `${ask ? 'Clean worktree for' : 'Cleaned worktree for'} ${who()}`
      break
    default:
      break
  }
  return facts
}
