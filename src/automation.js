// Automation vocabulary: the trigger kinds with real event sources, and
// their plain sentences.

import { SCHEDULE_DAYS, WEEKDAYS, WEEK_ORDER, parseBotSchedule, writeBotSchedule } from './bot-schedule.js'
import { harnessLabel } from './harness-names.js'
import { canonicalPermissionId, permissionModeItems, resolvePermissionWord } from './permission-modes.js'

export const KINDS = ['schedule', 'webhook']

const CLOCK = /^([01]\d|2[0-3]):[0-5]\d$/

/**
 * The time and the days of a schedule that follows the clock, or null for one
 * that does not: an interval, one date, a webhook, or a schedule this console
 * cannot read. `time` alone is every day, as rules have always stored it;
 * chosen days are a `cron`, in the form a bot's schedule has.
 */
export function clockSchedule(trigger) {
  if (trigger?.kind !== 'schedule' || trigger.once_at != null) return null
  if (trigger.cron) {
    const { custom, time, days } = parseBotSchedule(String(trigger.cron))
    return !custom && time && days ? { time, days } : null
  }
  return CLOCK.test(trigger.time ?? '') ? { time: trigger.time, days: [...WEEK_ORDER] } : null
}

const isWeekdays = (days) => days.length === 5 && WEEKDAYS.every((day) => days.includes(day))

function daySentence(days) {
  if (days.length === 7) return 'Every day'
  if (isWeekdays(days)) return 'Every weekday'
  const names = WEEK_ORDER.filter((day) => days.includes(day)).map((day) => SCHEDULE_DAYS[day])
  return `Every ${names.length > 1 ? `${names.slice(0, -1).join(', ')} and ${names.at(-1)}` : names[0]}`
}

export function whenSentence(trigger) {
  if (trigger?.kind === 'webhook') return 'A webhook arrives'
  if (Number.isFinite(trigger?.once_at)) {
    return `Once on ${new Date(trigger.once_at).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' })}`
  }
  if (trigger?.cron) {
    const clock = clockSchedule({ kind: 'schedule', cron: trigger.cron })
    return clock ? `${daySentence(clock.days)} at ${clock.time}` : 'A custom schedule'
  }
  if (trigger?.time) return `Every day at ${trigger.time}`
  if (trigger?.every_minutes) {
    const minutes = trigger.every_minutes
    return `Every ${minutes} minute${minutes === 1 ? '' : 's'}`
  }
  return 'No schedule'
}

/** RMA stops a run in which nothing happens for this long, unless its rule says otherwise. */
export const QUIET_MINUTES = 120

const minutesName = (minutes) => {
  const [count, unit] = minutes % 60 ? [minutes, 'minute'] : [minutes / 60, 'hour']
  return `${count} ${unit}${count === 1 ? '' : 's'}`
}

/** The times to choose from, with a rule's own when it is none of them. */
export function quietChoices(minutes) {
  return [...new Set([30, 60, 120, 360, 720, 1440, minutes ?? QUIET_MINUTES])]
    .sort((a, b) => a - b)
    .map((value) => ({ id: String(value), name: minutesName(value) }))
}

export const PRIORITY_LABELS = { essential: 'Essential', recommended: 'Recommended' }

/**
 * The schedule fields the form opens with: what a sentence gave, else what the
 * rule has saved, else every day at 09:00. A draft from a chat has no time,
 * because nobody chose one. `cadence` is null when there is none to show.
 */
export function openedSchedule(rule) {
  const none = { cadence: 'daily', time: '09:00', days: [], onceAt: null }
  if (rule?.schedule) return { ...none, ...rule.schedule }
  const trigger = rule?.trigger
  if (trigger?.kind !== 'schedule') return rule?.fromChat === true ? { ...none, time: '' } : none
  if (trigger.once_at != null) return { ...none, cadence: 'once', onceAt: trigger.once_at }
  const clock = clockSchedule(trigger)
  if (clock) {
    const cadence = clock.days.length === 7 ? 'daily' : isWeekdays(clock.days) ? 'weekdays' : 'weekly'
    return { ...none, cadence, time: clock.time, days: clock.days }
  }
  if (trigger.every_minutes) return { ...none, cadence: String(trigger.every_minutes) }
  return { ...none, cadence: null, time: '' }
}

/** Whether a cadence runs at a time of day. */
export const runsByClock = (cadence) => cadence === 'daily' || cadence === 'weekdays' || cadence === 'weekly'

/**
 * The trigger a schedule saves for the cadence the form shows. A time of day
 * is `time` when it is for every day and a `cron` when it is for chosen days;
 * a number of minutes is an interval. Only one of them is ever stored.
 */
export function scheduleTrigger(cadence, time, days = []) {
  if (cadence === 'daily' || (cadence === 'weekly' && days.length === 7)) return { kind: 'schedule', time }
  if (cadence === 'weekdays') return { kind: 'schedule', cron: writeBotSchedule(time, WEEKDAYS) }
  if (cadence === 'weekly') return { kind: 'schedule', cron: writeBotSchedule(time, days) }
  return { kind: 'schedule', every_minutes: Number(cadence) }
}

/**
 * What a run does when it needs an approval and nobody is there: the one line
 * under the form's Permission. `modes` and `fallback` are the App's own list and
 * default, and `word` is the rule's pick.
 */
export function unattendedLine(modes, word, fallback, app = 'The App') {
  const id = resolvePermissionWord(modes, word || fallback)
  const items = permissionModeItems(modes)
  const item = items.find((mode) => mode.id === id)
  const mode = item?.canonical ?? canonicalPermissionId(id)
  if (mode === 'bypass_permissions') return `${app} acts without asking, so a run waits only if it has a question for you.`
  // An App that cannot ask says so in its Manual mode's own words, and that is
  // as true in its other modes.
  if (items.some(({ detail }) => /can.t ask/i.test(detail ?? ''))) {
    return `${app} cannot ask for approval. It refuses what this permission does not allow, and the run goes on.`
  }
  if (mode === 'auto') return 'AI reviews each command. If a run still needs you, it waits, and the rule does not run again until you answer.'
  return 'If a run needs approval and nobody is there, it waits for you, and the rule does not run again until you answer.'
}

/**
 * The effort a rule should save for the model it picked: only a tier that
 * model's own catalog offers. A model switch that leaves the word behind
 * would save a pick the harness cannot run, so it is dropped instead.
 */
export function chosenEffort(effort, tiers) {
  if (!effort) return undefined
  return (Array.isArray(tiers) ? tiers : []).includes(effort) ? effort : undefined
}

// The dirty test lives in form-dirty.js now, because the endpoint editor asks
// the same question and a second copy would drift. Re-exported here so the
// rule editor's import keeps reading as automation's own.
export { formDiffers } from './form-dirty.js'

// ---- the list's search ----
//
// Search matches what a collapsed row prints:
// the rule's name, the sentence its trigger shows (which carries the trigger's
// own kind words and its time) and the harness's display name. The label is the
// row's own, read from the daemon's harness list when the caller passes it, so
// a rule on a plugin's harness prints the name that plugin ships and is found
// by that name too. It does not match what a row does not show - the task text,
// the project, the machine - because a result you cannot see is worse than no
// result, and it follows the same rule the plugins Discover search follows:
// every whitespace-separated word must appear somewhere in what the row shows.
//
// A rule's switch is not a word: a disabled rule is still a rule in the list,
// and searching for its name finds it whatever its state.

export const RULE_EMPTY_NONE = 'No rules yet'

/** The words the row puts on screen for this rule, one entry per field,
 *  lowercased. Kept apart rather than joined because a query word must not be
 *  able to match across the boundary between two fields. `harnesses` is the
 *  daemon's list, for a harness this build has no name of its own for. */
export function ruleParts(rule, harnesses = null) {
  return [rule?.name, whenSentence(rule?.trigger), harnessLabel(rule?.harness, harnesses), PRIORITY_LABELS[rule?.priority]]
    .filter((part) => typeof part === 'string' && part.length > 0)
    .map((part) => part.toLowerCase())
}

/** The words the row puts on screen for this rule, lowercased, as one string
 *  for anything that wants to show what was searched. Matching does not use it:
 *  see matchesRule. */
export function ruleHaystack(rule, harnesses = null) {
  return ruleParts(rule, harnesses).join(' ')
}

/** The query's words, trimmed and lowercased; [] means no filter. */
export function queryWords(query) {
  return String(query ?? '')
    .trim()
    .toLowerCase()
    .split(/\s+/)
    .filter(Boolean)
}

/** Whether one rule shows what the query asks for. Each word is tested against
 *  each field on its own: a joined string would answer "andu" for the name
 *  "Stand" and the harness "Up", a result the row does not visibly contain. */
export function matchesRule(rule, query, harnesses = null) {
  const words = queryWords(query)
  if (!words.length) return true
  const parts = ruleParts(rule, harnesses)
  return words.every((word) => parts.some((part) => part.includes(word)))
}

/** The rules to draw, in the order the list already had them. */
export function searchRules(rules, query, harnesses = null) {
  return (Array.isArray(rules) ? rules : []).filter((rule) => matchesRule(rule, query, harnesses))
}

/** The quiet line under the field while a query is on: "3 of 12 rules". */
export function ruleCountLine(shown, total) {
  return `${shown} of ${total} ${total === 1 ? 'rule' : 'rules'}`
}

/** The answer when a query matches nothing: it names the query. */
export function ruleEmptyLine(query) {
  const words = String(query ?? '').trim()
  return words ? `No rules match “${words}”.` : RULE_EMPTY_NONE
}

// ---- when no rule can run ----
//
// A rule fires on a machine whose agent is online, and GET /machines is the
// only source of that fact (the account's device list answers a different
// question: who may drive this computer from elsewhere, not who runs a rule
// here, so it is deliberately not mixed in - saying "your rules cannot run"
// because no *device* is a machine would be a lie while the daemon would
// happily fire a rule whose machine is this computer).
//
// What the daemon's list can actually say, read from this tree:
//
//   * this computer's row is created `online` on every daemon start and no
//     code path ever changes it (openremote-core/src/store.rs,
//     `ensure_this_machine`);
//   * a machine added by hand is created `waiting`, and nothing in this tree
//     flips it to `online` - the rule engine skips it until its agent checks
//     in (supervisor.rs: "hasn't checked in - the rule waits");
//   * `offline` is defined in the machine model but no code path writes it.
//
// So the row is silent in normal operation: this computer is always on. The
// one state a person can really meet is a list of machines that have not
// checked in yet, and that is the sentence worth writing. A list that has not
// answered is silence too (unknown is not empty, signed out or not), and a
// list with no rows at all cannot happen here, so it invents nothing.
//
// The rules list stays exactly as it was under this line: a saved rule is not
// broken because its machine is asleep, and every rule stays readable and
// editable while the line is up.

/** How every sentence below starts: what a rule waits for. */
const MACHINE_FIRST = 'A rule runs on a machine.'

/** The list has rows whose status is not one this console knows. */
export const MACHINE_UNKNOWN = `${MACHINE_FIRST} None is online right now, so open Machines to see them.`

/** Signed out, and no machine answers: signing in is the way to have one. */
export const MACHINE_SIGNED_OUT = `${MACHINE_FIRST} This computer is not signed in, so sign in to use one, or to make this computer one.`

/** The machine's own name, or a plain stand-in when the row carries none. */
const machineName = (machine) =>
  typeof machine?.name === 'string' && machine.name.trim() ? machine.name.trim() : 'A machine'

/**
 * The line above the rules list, or null when a machine is on (and while the
 * list has not answered, and when it answered with no machines at all).
 *
 * `machines` is the daemon's own list, one `{ name, status }` per machine;
 * `answered` is whether that list has answered at least once. The action
 * names the surface that changes it: 'machines' for the view whose self row
 * makes this computer a machine, 'account' for the sign-in door.
 */
export function machineNotice({ answered = false, machines = [], signedIn = false } = {}) {
  const list = (Array.isArray(machines) ? machines : []).filter((m) => m && typeof m === 'object')
  // A machine is on: nothing to say, whatever else the list holds.
  if (list.some((m) => m.status === 'online')) return null
  // The list has not answered: an empty list right now is silence, not a fact.
  if (!answered) return null
  // No rows at all cannot happen on a running daemon (it always lists this
  // computer); a line for it would be a sentence for a state nobody meets.
  if (list.length === 0) return null
  const action = signedIn ? 'machines' : 'account'
  if (!signedIn) return { text: MACHINE_SIGNED_OUT, action }
  const waiting = list.filter((m) => m.status === 'waiting')
  if (waiting.length > 0) {
    const first = machineName(waiting[0])
    const others = waiting.length - 1
    return {
      text:
        others === 0
          ? `${MACHINE_FIRST} ${first} has not come online yet, so open Machines when its agent is running.`
          : `${MACHINE_FIRST} ${first} and ${others} other ${others === 1 ? 'machine has' : 'machines have'} not come online yet, so open Machines when one of them is on.`,
      action,
    }
  }
  const offline = list.filter((m) => m.status === 'offline')
  if (offline.length > 0) {
    const first = machineName(offline[0])
    const others = offline.length - 1
    return {
      text:
        others === 0
          ? `${MACHINE_FIRST} ${first} is offline right now, so open Machines to see it and start its agent.`
          : `${MACHINE_FIRST} ${first} and ${others} other ${others === 1 ? 'machine is' : 'machines are'} offline right now, so open Machines to see them.`,
      action,
    }
  }
  return { text: MACHINE_UNKNOWN, action }
}

