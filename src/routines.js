// What bots do without being asked, in one vocabulary. The machine keeps three
// kinds (a routine on a schedule or an event, a goal, a check that only
// looks); a person sees one thing, a routine, that does something or only tells
// them.

import { DEFAULT_FIXED_SCHEDULE, parseBotSchedule, summarizeBotSchedule } from './bot-schedule.js'
import { consoleError } from './error-copy.js'
import { relativeTime } from './relative-time.js'
import { createViewRequest } from './view-request.js'

/// Asks Bots for one screen of a bot's panel: `{ bot, section }`.
export const botPanelRequest = createViewRequest()
/// Asks Automations for its list of every bot's routines.
export const routinesRequest = createViewRequest()

/// The order of what needs a look first.
export const ROUTINE_BANDS = ['running', 'warning', 'scheduled_on', 'event_or_manual', 'off_or_done']

export const CADENCES = [
  { id: 'every_hour', name: 'Every hour' },
  { id: 'every_4_hours', name: 'Every 4 hours' },
  { id: 'twice_daily', name: 'Twice a day' },
  { id: 'once_daily', name: 'Once a day' },
]

export const SCHEDULES = [
  { id: 'days', name: 'On set days, at a time' },
  { id: '*/30 * * * *', name: 'Every 30 minutes' },
  { id: '0 * * * *', name: 'Every hour' },
  { id: '0 */4 * * *', name: 'Every 4 hours' },
  { id: 'event', name: 'When something happens' },
]

/// The same list for a routine that only tells.
export const TELL_SCHEDULES = [...CADENCES, SCHEDULES.at(-1)]

/// Computers do not tell each other what they have started.
const ON_BOTH = 'Set up on two computers, it runs on both.'

/// What can start a routine. `github`: RMA asks GitHub for it.
export const EVENTS = [
  { id: 'check_failed', name: 'A check fails', github: true, repository: true, note: `RMA looks every two minutes. It sees GitHub Actions only. ${ON_BOTH}` },
  { id: 'pr_opened', name: 'Someone opens a pull request', github: true, repository: true, note: `Not ones you opened yourself. RMA looks every two minutes. ${ON_BOTH}` },
  { id: 'issue_opened', name: 'Someone opens an issue', github: true, repository: true, note: `Not ones you opened yourself. RMA looks every two minutes. ${ON_BOTH}` },
  { id: 'issue_assigned', name: 'An issue is assigned to me', github: true, note: `In any repository, but not ones you opened yourself. ${ON_BOTH}` },
  { id: 'chat_finished', name: 'A chat finishes', note: 'A chat you started, once it has been quiet for two minutes. Chats of bots do not count.' },
  { id: 'address_called', name: 'Something calls a web address', note: 'Only programs on the bot\'s own computer can call it.' },
]
const eventNamed = (id) => EVENTS.find((each) => each.id === id) ?? null

/// The step an event waits for, from what the machine said about it.
export const EVENT_NEEDS = {
  gh_missing: { short: 'Needs the GitHub CLI', line: 'This needs the GitHub CLI (gh) on the bot\'s computer. Install it, then run gh auth login.' },
  gh_signed_out: { short: 'Needs a GitHub sign-in', line: 'GitHub is signed out on the bot\'s computer. Run gh auth login in a terminal there.' },
  github_unreachable: { short: 'GitHub cannot be reached now', line: 'GitHub cannot be reached right now. The routine starts to work once it can.' },
}

const SERVICES = { github: 'GitHub', linear: 'Linear', slack: 'Slack' }

export const STARTERS = [
  { name: 'Morning brief', text: 'Every weekday at 9am tell me which pull requests are waiting and what blocks them' },
  { name: 'Watch for trouble', text: 'Every 4 hours let me know if an urgent issue needs me' },
  { name: 'Weekly report', text: 'Every Monday at 8am write a short report of how ready the next release is' },
]

export const ROUND_UP_MODES = [
  { id: 'report_to_chief', name: 'In the round-up' },
  { id: 'reach_directly', name: 'Tells you itself' },
  { id: 'excluded', name: 'Left out' },
]

const squeeze = (value) => String(value ?? '').toLowerCase().replace(/[^a-z0-9]/g, '')

/// The machine writes one cadence as `every4_hours`, `every_4_hours` or
/// `Every4Hours`, depending on where it is read.
export function cadenceId(value) {
  const said = squeeze(value)
  return CADENCES.find((each) => squeeze(each.id) === said)?.id ?? null
}

export const cadenceName = (value) => CADENCES.find((each) => each.id === cadenceId(value))?.name
  ?? (squeeze(value) === 'chiefofstaffschedule' ? 'With the round-up' : 'Every 4 hours')

export function localTimezone() {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC'
  } catch {
    return 'UTC'
  }
}

/// A cron expression as a person says it.
export function cronWords(cron) {
  const said = String(cron ?? '').trim()
  const schedule = parseBotSchedule(said)
  if (!schedule.custom) return summarizeBotSchedule(schedule)
  const [minute, hour, ...rest] = said.split(/\s+/)
  if (rest.join(' ') === '* * *') {
    if (minute === '0' && hour === '*') return 'Every hour'
    const minutes = hour === '*' && /^\*\/(\d+)$/.exec(minute)?.[1]
    if (minutes) return `Every ${minutes} minutes`
    const hours = minute === '0' && /^\*\/(\d+)$/.exec(hour)?.[1]
    if (hours) return `Every ${hours} hours`
  }
  return `Custom time: ${said}`
}

/// When a routine starts, in words.
export function whenWords(row, zone = localTimezone()) {
  if (row.kind === 'check_in') return cadenceName(row.cadence ?? row.starts)
  if (row.kind === 'goal' && !row.triggers?.length) return 'When you ask for it'
  if (row.event || row.kind === 'goal') {
    const name = eventNamed(row.event?.kind)?.name ?? 'Something happens'
    return `When ${name.charAt(0).toLowerCase()}${name.slice(1)}${row.event?.repository ? ` in ${row.event.repository}` : ''}`
  }
  const [, starts, zoned] = /^(.*?)\s*(?:\(([^)]+)\))?$/.exec(String(row.starts ?? '')) ?? []
  const cron = row.cron_5 ?? starts
  const timezone = row.timezone ?? zoned
  const words = cron ? cronWords(cron) : 'When you ask for it'
  return timezone && timezone !== zone ? `${words}, ${timezone.split('/').pop().replaceAll('_', ' ')} time` : words
}

/// One kept from before events worked. It stands still until somebody picks
/// what starts it.
export const needsAnEvent = (row) => row?.status !== 'completed' && (row?.kind === 'goal'
  ? Boolean(row.triggers?.length)
  : row?.kind === 'routine' && !row.event && row.cron_5 === '')

export function routineBand(row) {
  const said = String(row?.band ?? '').toLowerCase()
  if (ROUTINE_BANDS.includes(said)) return said
  if (row?.running) return 'running'
  if (row?.last_error || ['failed', 'stopped_max_steps', 'stopped_loop'].includes(row?.last_run_status)) return 'warning'
  if (row?.enabled === false) return 'off_or_done'
  return row?.kind === 'goal' ? 'event_or_manual' : 'scheduled_on'
}

/// The line under a routine's name, and whether it is a problem.
export function routineLine(row, zone) {
  const when = whenWords(row, zone)
  const until = row.event?.until ?? row.until
  const parts = [when, ...(row.kind === 'check_in' || row.event?.only_tells ? ['only tells you'] : []), ...(until ? [`until ${until}`] : [])]
  const band = routineBand(row)
  if (band === 'running') return { text: `Working now · ${when}`, trouble: false }
  if (row.last_error) return { text: `Did not finish: ${row.last_error}`, trouble: true }
  if (band === 'warning') return { text: `Did not finish last time · ${when}`, trouble: true }
  if (row.status === 'completed') return { text: 'Done', trouble: false }
  if (row.auto_paused) return { text: 'Paused itself: its last finds went unread', trouble: false }
  if (needsAnEvent(row)) return { text: 'Off. Open it and pick what starts it.', trouble: false }
  if (row.note) return { text: row.note, trouble: false }
  if (row.event && row.enabled !== false && row.watch?.problem) return { text: `${row.watch.problem} · ${when}`, trouble: true }
  return { text: [...parts, ...watchWords(row)].join(' · '), trouble: false }
}

const HELD_FOR_MS = 24 * 60 * 60 * 1000

/// What an event routine is doing now: what it held back, when it last started,
/// or when it last looked.
function watchWords(row, now = Date.now()) {
  const watch = row.event && row.enabled !== false ? row.watch : null
  if (!watch) return []
  const said = []
  if (watch.started_at_ms) said.push(`last started ${relativeTime(watch.started_at_ms, now)}`)
  else if (watch.checked_at_ms) said.push(`nothing yet, looked ${relativeTime(watch.checked_at_ms, now)}`)
  else said.push('nothing yet')
  if (watch.waiting) said.push(`${watch.waiting} waiting`)
  if (watch.left_out) said.push(`${watch.left_out} left out`)
  const { held } = watch
  if (held?.text && now < (held.until_ms ?? held.at_ms + HELD_FOR_MS)) said.push(held.text)
  return said
}

const byUrgency = (a, b) => ROUTINE_BANDS.indexOf(routineBand(a)) - ROUTINE_BANDS.indexOf(routineBand(b))
  || (a.next_fire_at_ms ?? Infinity) - (b.next_fire_at_ms ?? Infinity) || 0
export const sortRoutines = (rows) => rows.toSorted((a, b) => byUrgency(a, b) || String(a.name).localeCompare(String(b.name)))

/// One row per routine, whatever the machine keeps it as. The lists behind the
/// merged one know what the merged one does not: the event, the cadence.
export function joinRoutines({ rows, routines = [], goals = [], checks = [] }) {
  const about = new Map([
    ...routines.map((each) => [each.id, { cron_5: each.cron_5, timezone: each.timezone, last_run_status: each.last_run_status }]),
    ...goals.map((each) => [each.id, { triggers: each.triggers, status: each.status }]),
    ...checks.map((each) => [each.id, { cadence: each.cadence, auto_paused: each.auto_paused }]),
  ])
  const merged = rows ?? routines.map((each) => ({ ...each, what: each.instruction }))
  return sortRoutines(merged.filter((row) => row && typeof row === 'object').map((row) => ({
    ...row,
    kind: row.kind ?? 'routine',
    what: row.what ?? row.instruction ?? '',
    ...about.get(row.id),
  })))
}

const listed = (value) => (Array.isArray(value) ? value : [])

export async function readRoutines(api) {
  const quiet = (path) => api.call('GET', path).catch(() => null)
  const [all, goals, checks, found] = await Promise.all([api.call('GET', '/routines'), quiet('/goals'), quiet('/check-ins'), quiet('/check-in-items')])
  return {
    rows: joinRoutines({ rows: Array.isArray(all?.rows) ? all.rows : undefined, routines: listed(all?.routines), goals: listed(goals?.goals), checks: listed(checks?.check_ins) }),
    findings: listed(found?.items).filter((item) => item && item.status !== 'dismissed'),
  }
}

/// The bots that have routines, the one that needs a look first on top.
export function routinesByBot(rows, bots) {
  const ids = [...new Set([...rows.map((row) => row.bot_id), ...bots.filter((bot) => bot.automations?.length).map((bot) => bot.config.id)])]
  const groups = ids.map((id) => ({ id, bot: bots.find((bot) => bot.config.id === id) ?? null, rows: rows.filter((row) => row.bot_id === id) }))
  return groups.toSorted((a, b) => byUrgency(a.rows[0] ?? { enabled: false }, b.rows[0] ?? { enabled: false })
    || String(a.bot?.config.name).localeCompare(String(b.bot?.config.name)))
}

// ---- the editor ----

/// A name for a routine that was given none: its words without the time.
export function nameFrom(text) {
  const said = String(text ?? '').trim().split('\n')[0]
    .replace(/^@[\w-]+[,:]?\s+/, '')
    .replace(/^every\s+(?:\d+\s+(?:minutes?|hours?)|[a-z]+)(?:\s+(?:morning|evening))?(?:\s+at\s+\d{1,2}(?::\d{2})?\s*(?:am|pm)?)?[,:]?\s+/i, '')
    .replace(/[.\s]+$/, '')
  const short = said.length <= 56 ? said : said.slice(0, 57).replace(/\s+\S*$/, '')
  return short.charAt(0).toUpperCase() + short.slice(1)
}

export const newDraft = (bot = '') => ({
  bot, text: '', name: '', tells: false, cadence: 'every_4_hours', schedule: '0 9 * * 1-5', timezone: localTimezone(),
  onEvent: false, event: '', repository: '', until: '',
})

export function draftOf(row) {
  const onEvent = row.kind === 'goal' || Boolean(row.event) || needsAnEvent(row)
  return {
    ...newDraft(row.bot_id), text: row.what ?? '', name: row.name ?? '', tells: row.kind === 'check_in' || Boolean(row.event?.only_tells),
    ...(row.kind === 'check_in' ? { cadence: cadenceId(row.cadence ?? row.starts) ?? 'every_4_hours' } : {}),
    ...(row.kind === 'routine' && !onEvent ? { schedule: row.cron_5 ?? DEFAULT_FIXED_SCHEDULE, timezone: row.timezone ?? localTimezone() } : {}),
    ...(onEvent ? { onEvent, event: eventNamed(row.event?.kind)?.id ?? '', repository: row.event?.repository ?? '', until: row.event?.until ?? row.until ?? '' } : {}),
  }
}

/// Which choice of the When list a draft stands on.
export const scheduleChoice = (draft) => {
  if (draft.onEvent) return 'event'
  return draft.tells ? draft.cadence : SCHEDULES.find((each) => each.id === draft.schedule)?.id ?? 'days'
}

export const kindOf = (draft) => (draft.tells && !draft.onEvent ? 'check_in' : 'routine')

/// What the machine is told of a draft's event. One that only tells has no end:
/// it could not say that it came.
function eventOf(draft) {
  const until = draft.tells ? '' : draft.until.trim()
  return {
    kind: draft.event, only_tells: draft.tells,
    ...(eventNamed(draft.event)?.repository ? { repository: draft.repository.trim() } : {}),
    ...(until ? { until } : {}),
  }
}

/// What still has to be picked before an event can start anything, or null.
export function eventGap(draft) {
  const event = eventNamed(draft.event)
  if (!event) return 'Pick what starts it.'
  if (event.repository && !/^[\w.-]+\/[\w.-]+$/.test(draft.repository.trim())) return 'Pick the repository, written like owner/name.'
  return null
}

function eventAnswer(draft) {
  const event = eventNamed(draft.event)
  const tells = draft.does === 'only_tell'
  const patch = { tells, onEvent: true, event: event?.id ?? '', until: draft.done_when ?? '' }
  if (!event) return { patch, line: 'Pick what starts it, below.' }
  return { patch, line: `${whenWords({ event: { kind: event.id } })}${tells ? ', and it only tells you' : ''}.` }
}

/// What a sentence said about time, as a change to the draft and one line about
/// it.
export function readAnswer(outcome, botName = 'This bot') {
  const said = String(outcome?.detail ?? '')
  const draft = outcome?.draft
  if (outcome?.status === 'ready' && draft) {
    if (draft.starts === 'event') return eventAnswer(draft)
    if (draft.does === 'only_tell') {
      const cadence = cadenceId(draft.how_often) ?? 'every_4_hours'
      return { patch: { tells: true, cadence }, line: `${cadenceName(cadence)}, and it only tells you.` }
    }
    return { patch: { tells: false, onEvent: false, schedule: draft.cron_5, timezone: draft.timezone || localTimezone() }, line: `${cronWords(draft.cron_5)}.` }
  }
  if (outcome?.status === 'needs_more' && draft) {
    if (outcome.missing === 'event') return eventAnswer(draft)
    return { patch: { tells: draft.does === 'only_tell', onEvent: false }, line: 'Pick when, below.' }
  }
  if (outcome?.status !== 'refused') return { patch: null, line: '' }
  const service = /access to (\w+)/i.exec(said)?.[1]
  if (outcome.fix === 'connect_app') {
    // RMA has no such connection to offer: what a bot can open is up to its App.
    const name = SERVICES[service?.toLowerCase()] ?? (service ? service.charAt(0).toUpperCase() + service.slice(1) : 'this service')
    return { patch: null, line: `RMA cannot give ${botName} access to ${name}, but its App may have it. Pick when, below.` }
  }
  if (/one-shot/i.test(said)) return { patch: null, line: 'A routine repeats. For something once, ask the bot in its conversation, or pick how often below.' }
  if (/support every hour/i.test(said)) return { patch: { tells: true }, line: 'It can look every hour, every 4 hours, twice a day or once a day.' }
  if (/public web/i.test(said)) return { patch: { tells: false }, line: 'A routine that only tells you cannot open web pages, so this one does it.' }
  if (/already watching/i.test(said)) return { patch: { tells: true }, line: `${botName} already watches for this.` }
  if (/minimum cadence|every 15 minutes|below/i.test(said)) return { patch: null, line: 'The shortest time between two runs is 15 minutes.' }
  return { patch: null, line: said }
}

export const NEEDS_NEWER = 'This needs a newer RMA on the machine that runs the bot.'
const tooOld = (err) => err?.status === 405 || err?.status === 501 || (err?.status === 404 && !/routine/i.test(err.message ?? ''))
const at = (id) => encodeURIComponent(id)

/// What can start a routine on this machine: what each event needs, and the
/// repositories of its projects.
export async function readEvents(api) {
  try {
    const answer = await api.call('GET', '/event-routines')
    return {
      needs: Object.fromEntries(listed(answer?.events).map((each) => [each.kind, each.needs ?? null])),
      repositories: listed(answer?.repositories),
    }
  } catch (err) {
    if (tooOld(err)) throw consoleError(NEEDS_NEWER)
    throw err
  }
}

/// The address that starts a routine, or null on a computer that may not see
/// it. `renew` ends the old one.
export async function readAddress(api, id, renew = false) {
  try {
    return (await api.call(renew ? 'POST' : 'GET', `/event-routines/${at(id)}/address`))?.url ?? null
  } catch (err) {
    if ([401, 403, 404, 405].includes(err?.status)) return null
    throw err
  }
}

const REPOSITORY_KEY = 'openremote.routine-repository'
/// The repository picked last, for the next routine that needs one.
export function lastRepository() {
  try {
    return globalThis.localStorage?.getItem(REPOSITORY_KEY) ?? ''
  } catch {
    return ''
  }
}
function keepRepository(draft) {
  if (!draft.onEvent || !eventNamed(draft.event)?.repository) return
  try {
    globalThis.localStorage?.setItem(REPOSITORY_KEY, draft.repository.trim())
  } catch {
    // It is picked again next time.
  }
}

/// `row` is what it takes the place of, in one step on the machine.
async function createOnEvent(api, draft, row = null) {
  const name = draft.name.trim() || nameFrom(draft.text) || 'Routine'
  try {
    const made = await api.call('POST', '/event-routines', {
      bot_id: draft.bot, name, instruction: draft.text.trim(), event: eventOf(draft),
      enabled: !row || needsAnEvent(row) || row.enabled !== false, ...(row ? { replaces: row.id } : {}),
    })
    return made?.routine?.id
  } catch (err) {
    if (tooOld(err)) throw consoleError(NEEDS_NEWER)
    throw err
  }
}

async function create(api, draft) {
  if (draft.onEvent) return createOnEvent(api, draft)
  const name = draft.name.trim() || nameFrom(draft.text) || 'Routine'
  const instruction = draft.text.trim()
  if (draft.tells) {
    const made = await api.call('POST', '/check-ins', { bot_id: draft.bot, subject: name, instruction, cadence: draft.cadence })
    return made?.check_in?.id
  }
  const made = await api.call('POST', '/routines', { bot_id: draft.bot, name, instruction, cron_5: draft.schedule.trim(), timezone: draft.timezone, enabled: true })
  return made?.routine?.id
}

async function patch(api, id, body) {
  try {
    await api.call('PATCH', `/routines/${at(id)}`, body)
  } catch (err) {
    // An older machine refuses the field it does not know.
    if (tooOld(err) || (body.event && err?.status === 422)) throw consoleError(NEEDS_NEWER)
    throw err
  }
}

/// Makes a routine, or changes one in place. One that becomes another kind is
/// made anew, and the old one goes once the new one is there.
export async function saveRoutine(api, draft, row = null) {
  if (!draft.text.trim()) throw consoleError('Say what it should do.')
  if (!draft.bot) throw consoleError('Pick a bot.')
  // A goal nothing starts, as a bot keeps for itself, may stay one.
  const staysGoal = row?.kind === 'goal' && !needsAnEvent(row) && draft.onEvent && !draft.tells && !draft.event
  const gap = draft.onEvent && !staysGoal ? eventGap(draft) : null
  if (gap) throw consoleError(gap)
  const id = await (row ? change(api, draft, row, staysGoal) : create(api, draft))
  keepRepository(draft)
  return id
}

async function change(api, draft, row, staysGoal) {
  if (!staysGoal && kindOf(draft) !== row.kind) {
    if (draft.onEvent) return createOnEvent(api, draft, row)
    // Asked before anything is made: an older machine could not finish this.
    await patch(api, row.id, {})
    const id = await create(api, draft)
    if (row.enabled === false && !needsAnEvent(row) && id) await patch(api, id, { enabled: false })
    await api.call('DELETE', `/routines/${at(row.id)}`)
    return id
  }
  const before = draftOf(row)
  const body = {}
  const name = draft.name.trim() || nameFrom(draft.text)
  if (name !== before.name) body.name = name
  if (draft.text.trim() !== before.text.trim()) body.instruction = draft.text.trim()
  if (row.kind === 'check_in' && draft.cadence !== before.cadence) body.cadence = draft.cadence
  if (row.kind === 'routine' && draft.onEvent) {
    const event = eventOf(draft)
    if (JSON.stringify(event) !== JSON.stringify(eventOf(before))) body.event = event
  } else if (row.kind === 'routine' && (before.onEvent || draft.schedule.trim() !== before.schedule)) {
    Object.assign(body, { cron_5: draft.schedule.trim(), timezone: draft.timezone })
  }
  if (row.kind === 'goal' && draft.until.trim() !== before.until) body.success_criteria = draft.until.trim() || null
  // It was off only because nothing could start it.
  if (needsAnEvent(row)) body.enabled = true
  if (Object.keys(body).length) await patch(api, row.id, body)
  return row.id
}

export async function switchRoutine(api, row, on) {
  if (row.kind === 'check_in') return patch(api, row.id, { enabled: on })
  return api.call('POST', `/${row.kind === 'goal' ? 'goals' : 'routines'}/${at(row.id)}/${on ? 'resume' : 'pause'}`)
}

/// Starts it now; its chat's id comes back.
export async function runRoutine(api, row) {
  const answer = await api.call('POST', `/routines/${at(row.id)}/run`)
  if (answer?.error) throw consoleError(answer.error)
  return answer?.session_id ?? null
}

export async function removeRoutine(api, row) {
  try {
    await api.call('DELETE', `/routines/${at(row.id)}`)
  } catch (err) {
    // An older machine only finds the ones on a schedule here.
    if (row.kind !== 'routine' && (err?.status === 404 || tooOld(err))) throw consoleError(NEEDS_NEWER)
    throw err
  }
}

export const finishRoutine = (api, row) => api.call('POST', `/goals/${at(row.id)}/complete`)
