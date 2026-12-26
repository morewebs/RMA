// What the Other assistants page shows, worked out from what the daemon says.

import { signedIn } from '../../cloud.js'
import { consoleError, errorCopy } from '../../error-copy.js'
import { relativeTime } from '../../relative-time.js'
import { list, text } from '../../shape.js'

export const ACTIVITY_PAGE = 30
export const ACTIVITY_MOST = 200

export const ACCESS = [
  { id: 'read', name: 'Read files', detail: 'Open and search files. Nothing is changed.' },
  { id: 'edit', name: 'Read and edit files', detail: 'Also create and change files. No commands.' },
  { id: 'full', name: 'Everything, including commands', detail: 'Commands can do anything your account on this computer can do.' },
]

/** A time as epoch milliseconds, from milliseconds, seconds or a date. */
export function epochMs(value) {
  if (typeof value === 'string' && !/^\d+(\.\d+)?$/.test(value)) return Date.parse(value) || 0
  const number = Number(value)
  if (!Number.isFinite(number) || number <= 0) return 0
  return number < 1e11 ? number * 1000 : number
}

export function when(at, now) {
  return at ? relativeTime(at, now) : 'not yet'
}

export function duration(ms) {
  if (!Number.isFinite(ms) || ms < 0) return ''
  if (ms < 1000) return 'under a second'
  const seconds = Math.round(ms / 1000)
  if (seconds < 60) return `${seconds} s`
  const minutes = Math.floor(seconds / 60)
  if (minutes < 60) return seconds % 60 ? `${minutes} min ${seconds % 60} s` : `${minutes} min`
  return `${Math.floor(minutes / 60)} h ${minutes % 60} min`
}

const count = (value) => (Number.isFinite(value) && value >= 0 ? value : null)
const withId = (row) => row && typeof row.id === 'string' && row.id

export function readEntry(raw) {
  if (!withId(raw)) throw consoleError('the background service returned an activity entry this page cannot read')
  return {
    id: raw.id,
    at: epochMs(raw.at),
    agent: text(raw.agent?.name) || 'An assistant',
    tool: text(raw.tool),
    summary: text(raw.summary) || text(raw.path),
    path: text(raw.path),
    status: ['running', 'done', 'failed', 'stopped'].includes(raw.status) ? raw.status : 'done',
    durationMs: count(raw.duration_ms),
    exitCode: Number.isInteger(raw.exit_code) ? raw.exit_code : null,
    taskId: text(raw.task_id) || null,
    added: count(raw.added),
    removed: count(raw.removed),
    undo: ['available', 'undone'].includes(raw.undo) ? raw.undo : 'none',
    command: text(raw.command),
    diff: text(raw.diff),
    // What an edit answered the assistant says less than its diff.
    output: raw.diff ? '' : text(raw.output),
    cut: raw.diff ? raw.diff_truncated === true : raw.output_truncated === true,
  }
}

export function readState(raw) {
  if (typeof raw?.enabled !== 'boolean') {
    throw consoleError('the background service returned settings this page cannot read')
  }
  return {
    enabled: raw.enabled,
    access: ACCESS.some(({ id }) => id === raw.access) ? raw.access : 'full',
    startIn: text(raw.start_in) || null,
    defaultStartIn: text(raw.default_start_in),
    computer: text(raw.computer) || 'This computer',
    shell: text(raw.shell),
    cloud: {
      state: text(raw.cloud?.state),
      canManage: raw.cloud?.can_manage !== false,
      privacyMode: text(raw.cloud?.privacy_mode) || null,
    },
    // A link deleted from another device is no longer worth copying.
    link: raw.endpoint?.state === 'gone' ? null : text(raw.endpoint?.url) || null,
    linkState: text(raw.endpoint?.state) || null,
    agents: list(raw.agents).filter((row) => row?.client_id).map((row) => ({
      id: row.client_id,
      name: text(row.name) || 'Unnamed assistant',
      firstSeen: epochMs(row.first_seen_at),
      lastSeen: epochMs(row.last_seen_at),
    })).sort((a, b) => a.firstSeen - b.firstSeen || (a.id < b.id ? -1 : 1)),
    agentsError: raw.agents_error ? text(raw.agents_error?.code) || text(raw.agents_error) || 'unknown' : null,
    tasks: list(raw.tasks).filter(withId).map((row) => ({
      id: row.id,
      agent: text(row.agent_name) || text(row.agent?.name) || 'An assistant',
      command: text(row.command),
      cwd: text(row.cwd),
      startedAt: epochMs(row.started_at_ms ?? row.started_at),
      running: row.running !== false,
      exitCode: Number.isInteger(row.exit_code) ? row.exit_code : null,
    })),
    activity: list(raw.activity).filter(withId).map(readEntry),
  }
}

const LINGER = 20_000

/**
 * The commands to list. The service names only the running ones; one that
 * ends keeps its place for a while, marked as ended, instead of closing the
 * gap under a pointer on its way to another Stop. New ones join at the end
 * for the same reason.
 */
export function foldTasks(shown, tasks, now, reading = false) {
  const live = new Map(tasks.filter(({ running }) => running).map((task) => [task.id, task]))
  const ended = new Map(tasks.filter(({ running }) => !running).map((task) => [task.id, task]))
  const kept = shown
    .map((task) => live.get(task.id) ?? { ...task, ...ended.get(task.id), running: false, endedAt: task.endedAt ?? now })
    .filter((task) => task.running || reading || now - task.endedAt < LINGER)
  const have = new Set(kept.map(({ id }) => id))
  const fresh = [...live.values()].filter(({ id }) => !have.has(id)).sort((a, b) => a.startedAt - b.startedAt)
  return [...kept, ...fresh]
}

/** The list with one entry read again. What already ended or was undone stays so. */
export function mergeEntry(shown, entry) {
  return shown.map((old) => {
    const older = (old.undo === 'undone' && entry.undo !== 'undone') || (old.status !== 'running' && entry.status === 'running')
    return old.id !== entry.id || older ? old : entry
  })
}

/**
 * New activity goes on top, unless the person is reading the list: then the
 * rows they see are updated in place and the new ones wait to be asked for.
 */
export function foldActivity(shown, incoming, reading) {
  if (!reading || !shown.length) return { shown: incoming, waiting: 0 }
  const latest = new Map(incoming.map((entry) => [entry.id, entry]))
  const have = new Set(shown.map(({ id }) => id))
  const oldestShown = shown[shown.length - 1].at
  const updated = shown.map((entry) => latest.get(entry.id) ?? entry)
  const missing = incoming.filter(({ id }) => !have.has(id))
  return {
    // Older rows were asked for with "Show older" and join below.
    shown: [...updated, ...missing.filter(({ at }) => at < oldestShown)],
    waiting: missing.filter(({ at }) => at >= oldestShown).length,
  }
}

const VERBS = {
  OpenProject: 'Opened', Read: 'Read', Glob: 'Looked for', Grep: 'Searched for', Write: 'Wrote', Edit: 'Edited',
  Bash: 'Ran', PowerShell: 'Ran', TaskOutput: 'Checked', TaskStop: 'Stopped',
}

export function entryView(entry) {
  const ran = entry.tool === 'Bash' || entry.tool === 'PowerShell'
  const failed = entry.status === 'failed' || (entry.status === 'done' && entry.exitCode > 0)
  let status = { running: 'Running', done: 'Done', failed: 'Failed', stopped: 'Stopped' }[entry.status]
  if (entry.undo === 'undone') status = 'Undone'
  else if (failed && entry.exitCode != null) status = `Exit code ${entry.exitCode}`
  return {
    verb: VERBS[entry.tool] ?? (entry.tool || 'Used a tool'),
    status,
    tone: entry.undo === 'undone' ? 'quiet' : entry.status === 'running' ? 'live' : failed ? 'bad' : 'quiet',
    changes: entry.added != null || entry.removed != null ? { added: entry.added ?? 0, removed: entry.removed ?? 0 } : null,
    ran,
  }
}

export function taskStatus(task, now) {
  if (task.running) return `Running for ${duration(Math.max(0, now - task.startedAt))}`
  return task.exitCode == null ? 'Ended' : task.exitCode === 0 ? 'Finished' : `Ended with exit code ${task.exitCode}`
}

/** A button's text with what it acts on, for its accessible name. */
export const buttonName = (label, subject) => (subject ? `${label} ${subject}` : undefined)

// How long a refusal counts by itself. The service asks moreweb again every
// ten seconds, and what it says after that is newer.
const REFUSAL_COUNTS = 15_000

/** Whether a sign-in finished since a refusal, going by the daemon's count of them. */
export const signedInSince = (refused, revision) => refused != null && refused.revision !== revision

/**
 * Whether moreweb no longer accepts this computer's account sign-in, though
 * it is still connected. `refused` is the last refusal: when it came, and the
 * count of finished sign-ins then.
 */
export function signInEnded(state, refused, now, revision) {
  return state?.agentsError === 'signed_out'
    || (refused != null && !signedInSince(refused, revision) && now - refused.at < REFUSAL_COUNTS)
}

/** Why the page is off after a new link was asked for, or null while it is still on. */
export function newLinkProblem(error, state) {
  if (!state || state.enabled) return null
  return state.link ? problem(error) : 'The old link was removed, but a new one could not be made. Turn this on again to make one.'
}

/**
 * What stands between assistants and this computer, or null. `need` is the
 * one thing that fixes it: 'sign-in', 'allow', 'link' or nothing to press.
 */
export function connectionNotice(state, account, { signInEnded = false, signingIn = false } = {}) {
  const known = typeof account?.state === 'string' ? account : state.cloud
  if (known.state && !signedIn(known)) {
    const ended = known.state === 'revoked' || known.state === 'relink'
    if (known.state === 'signing_in') return { need: 'sign-in', text: 'Finish signing in to your moreweb account in your browser.' }
    return {
      need: 'sign-in',
      text: ended
        ? 'Your moreweb sign-in on this computer ended. Sign in again so assistants can reach it.'
        : state.enabled
          ? 'This computer is signed out of your moreweb account, so assistants cannot reach it.'
          : 'Sign in to your free moreweb account first. Assistants use it to reach this computer.',
    }
  }
  if (!state.cloud.canManage) {
    return { need: null, text: 'This computer joined your account with a code, so it cannot set up its own link. To let other assistants use it, sign in with your account instead.' }
  }
  if (signInEnded) {
    return {
      need: 'sign-in',
      again: true,
      text: signingIn ? 'Finish signing in to your moreweb account in your browser.'
        : state.enabled
          ? 'Your moreweb sign-in on this computer ended. Assistants that are already connected keep working, but you have to sign in again to change the link or disconnect one.'
          : 'Your moreweb sign-in on this computer ended. Sign in again to turn this on.',
    }
  }
  if (!state.enabled) return null
  if (state.cloud.privacyMode === 'e2ee') {
    return { need: 'allow', text: 'Your account is back to end-to-end encryption only, so assistants cannot connect.' }
  }
  if (['offline', 'unreachable'].includes(state.cloud.state)) {
    return { need: null, text: 'This computer cannot reach moreweb right now, so assistants cannot connect. Everything on this page except the link still works, and RMA keeps trying.' }
  }
  if (!state.link) {
    return state.linkState === 'gone'
      ? { need: 'link', action: 'Create a new link', text: 'The link to this computer was deleted, so assistants cannot connect. A new link has to be added to each of them.' }
      : { need: 'link', action: 'Create the link', text: 'This computer has no link yet.' }
  }
  if (state.linkState === 'paused') {
    return { need: 'link', action: 'Resume', text: 'The link was paused from another device, so assistants cannot connect.' }
  }
  return null
}

const REASONS = {
  gateway_too_old: 'Links for other assistants are not available from moreweb yet. Try again later.',
  cloud_unreachable: 'moreweb could not be reached. Check your internet connection and try again.',
  unreachable: 'moreweb could not be reached. Check your internet connection and try again.',
  cloud_offline: 'moreweb could not be reached. Check your internet connection and try again.',
  signed_out: 'Sign in to your moreweb account first.',
  sign_in_expired: 'Your moreweb sign-in on this computer ended. Sign in again.',
  changed_since: 'This file changed after the assistant edited it, so it was left alone. Undoing now would lose the newer changes.',
  not_found: 'This entry is no longer kept.',
  cannot_undo: 'The earlier version of this file was not kept, so this cannot be undone here.',
  already_undone: 'This change was already undone.',
  undo_failed: 'The file could not be put back. Check that it is not open in another program, then try again.',
  account_sign_in_required: 'This computer joined your account with a code, so it cannot set up its own link. Sign in with your account instead.',
  device_revoked: 'This computer was removed from your account. Sign in again.',
  bad_folder: 'That folder no longer exists on this computer. Choose another one.',
  not_running: 'That command had already ended.',
  still_running: 'Some of this command would not end. Try again, or end it in your system’s task manager.',
  some_still_running: 'Some commands would not end. Try again, or end them in your system’s task manager.',
  turned_off: 'This was turned off while the link was being made.',
}

export const agentsProblem = (code) => code === 'gateway_too_old'
  ? 'The list of connected assistants is not available from moreweb yet.'
  : code === 'sign_in_expired' || code === 'signed_out'
    ? 'Sign in again to see connected assistants.'
    : 'Connected assistants could not be loaded from moreweb. RMA keeps trying.'

export function problem(error) {
  // The service says why when it knows more than that the file is gone.
  if (error?.code === 'cannot_undo' && error.body?.not_undoable && error.message) return error.message
  if (REASONS[error?.code]) return REASONS[error.code]
  if (error?.status === 404 && /^HTTP 404$|not found/i.test(error.message ?? '')) {
    return 'The RMA service on this computer does not have this yet. Quit RMA, open it again, and retry.'
  }
  return errorCopy(error)
}
