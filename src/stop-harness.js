// Stopping one harness's chats.
//
// Six harnesses run in one window, and the console offered one grouping:
// everything. A person who wants to end the Claude work and keep the Codex
// work had to visit each chat. This module turns the same running set into
// per-harness rows, so the palette can offer one page that stops a single
// harness's chats.
//
// It does not re-implement the stop rules. `stopTargets` already answers
// "which of these sessions can this console stop, and which are on another
// computer"; each harness is that call over the whole list with that
// harness's chats as the work to stop. An idle lead goes with its running
// workers of the same app, and a worker under another app's lead is a root
// of its own here, so that lead is left alone. A stop takes down everything
// under the chat it starts from, though, whatever app runs each chat: so
// another app's workers under this app's chats stop too. They are named in
// the question before the press, and counted apart in the outcome, never
// as this app's. The question, the names under it and the skipped-chats
// aside are the stop-all ones; only the sentences that name a harness are
// new here.
//
// What is offered is what can be done: a harness appears only when at least
// one of its running chats is on this computer. A harness whose running
// chats are all on another computer cannot be stopped from here, and a row
// that would stop nothing is a lie in a list of actions.

import { harnessName } from './harness-names.js'
import { stopSummary, stopTargets } from './stop-everything.js'

const WORDS = ['none', 'One', 'Two', 'Three', 'Four', 'Five', 'Six', 'Seven', 'Eight', 'Nine']

// Sentence-initial capital for the small numbers a person stops by hand.
function word(n) {
  return WORDS[n] ?? String(n)
}

/** The palette row that opens the page. */
export const HARNESS_STOP_NAME = "Stop one app's chats"

/** The page's own line, above the list: the scope, said before the press. */
export const HARNESS_PICK_LINE = 'Only chats running on this computer can stop; the rest keep running.'

/** Said on the page when the work it was opened for has ended already. */
export const HARNESS_EMPTY_LINE = 'Nothing is running on this computer any more.'

/** The same, on a console that runs no chats of its own (the web, a phone). */
export const HARNESS_EMPTY_LINE_EVERYWHERE = 'Nothing is running any more.'

/** "2 chats" and "1 chat", the noun every sentence here carries. */
function chats(n) {
  return n === 1 ? '1 chat' : `${n} chats`
}

/**
 * The stop plan for one harness: stopTargets over the whole list, with that
 * harness's chats as the work to stop. `others` is the chats of other apps
 * the plan's stops take down with them.
 */
export function harnessTargets(sessions, harness, scope = {}) {
  return stopTargets(sessions, { ...scope, picked: (session) => session?.harness === harness })
}

/**
 * The harnesses that can be stopped right now, one row each, biggest first.
 *
 * The order is the count, because the harness spending the most is the one a
 * stop is usually about; ties fall to the console's own name for the harness,
 * so two polls of the same set never reshuffle the page under a cursor.
 * `scope` is stopTargets' own (`thisDevice`, `everywhere`, `reachable`).
 */
export function harnessStops(sessions, scope = {}) {
  const list = Array.isArray(sessions) ? sessions : []
  const harnesses = new Set(list.map((session) => session?.harness).filter(Boolean))
  const rows = []
  for (const id of harnesses) {
    const targets = harnessTargets(list, id, scope)
    // Nothing this console can stop: not offered, whatever runs elsewhere.
    if (targets.stoppable.length === 0) continue
    rows.push({
      id,
      name: harnessName(id),
      count: targets.stoppable.length,
      elsewhere: targets.elsewhere.length,
    })
  }
  return rows.sort((a, b) => b.count - a.count || a.name.localeCompare(b.name))
}

/** The root row's quiet sub line: how much work the page would end. */
export function harnessStopSub(rows) {
  const list = rows ?? []
  if (list.length === 0) return ''
  const total = list.reduce((sum, row) => sum + row.count, 0)
  if (list.length === 1) return `${chats(total)} in ${list[0].name}`
  return `${chats(total)} in ${list.length} apps`
}

/** The confirm, naming the harness and the count: the two facts to read. */
export function harnessQuestion(name, count) {
  return `Stop ${chats(count)} in ${name}?`
}

/**
 * Said under the question when another app's workers run under the chats it
 * names: they stop with them. `count` is the chats the question names.
 */
export function harnessOthersAside(others, count) {
  const n = (others ?? []).length
  if (n === 0) return ''
  const under = count === 1 ? 'it' : 'them'
  const apps = new Set(others.map((session) => harnessName(session.harness)))
  if (apps.size > 1) return `${word(n)} workers of other apps under ${under} will stop too.`
  const [app] = apps
  return n === 1 ? `One ${app} worker under ${under} will stop too.` : `${word(n)} ${app} workers under ${under} will stop too.`
}

// The outcome's sentence for the chats outside the app that stopped with
// its chats: workers under them, of another app or started meanwhile. The
// question before the press said where they are, so this only counts.
function othersLine(others, stopped) {
  if (!others) return ''
  const workers = others === 1 ? 'worker' : 'workers'
  if (stopped === 0) return `${word(others)} ${workers} stopped.`
  return `${word(others)} more ${workers} stopped too.`
}

/** Said while the stops are still landing; the outcome follows. */
export function harnessStopping(name, count) {
  return `Stopping ${chats(count)} in ${name}.`
}

/**
 * What happened, with the harness named. The rest of the sentence is
 * stop-everything's own, verbatim: a skipped chat is named rather than
 * hidden, and a chat that is already gone is not a failure. Its first
 * sentence only counts ("Stopped 2."), so this replaces that sentence with
 * the one that says whose work stopped, followed by the workers outside the
 * app that stopped with it (`others`), which are never counted as its own.
 */
export function harnessSummary({ name, stopped = 0, others = 0, elsewhere = 0, unreachable = 0, unreachableOn = [], gone = 0, failed = 0 } = {}) {
  const rest = stopSummary({ stopped, elsewhere, unreachable, unreachableOn, gone, failed }).replace(/^[^.]*\.\s*/, '')
  const head = stopped > 0 ? `Stopped ${chats(stopped)} in ${name}.` : `Nothing was stopped in ${name}.`
  return [head, othersLine(others, stopped), rest].filter(Boolean).join(' ')
}
