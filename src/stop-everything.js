// Stop everything: the palette's one command that ends every running chat,
// for a person closing the laptop rather than visiting six chats.
//
// A running chat is one whose turn is live or about to be: working, waiting,
// or still starting (a worker spawned in a burst runs its brief once it has
// booted). Chats are stopped by team, not one at a time. A lead that ended
// its turn to wait for its workers is idle, and stopping its workers alone
// sends each one's "was stopped" report to it, which starts it again: so a
// team with anything live in it is stopped from its root, the idle lead
// included, in one request that takes the whole tree down without those
// reports (stop-tree.js).
//
// The words come from status-words.js, which folds the console's "running"
// onto the daemon's working, so a session row built from a chat record counts
// exactly like one straight from the poll. Comparing against the daemon's
// spelling here was how the one chat still burning a meter stayed out of the
// count.
//
// Where a chat runs is its `executor`: the device a synced chat runs on, or
// null for a private chat on this computer. On a computer that runs chats,
// the command is about the work that computer runs (closing the laptop ends
// nothing on the build box), so a team whose lead runs elsewhere is named
// and skipped rather than failed. Where the whole account is on screen (Cloud,
// the web console and the phone) it stops them where they run instead, and
// names the computers it cannot reach.
//
// Pure rules only. CommandPalette does the asking and the calling, so the
// counting, the order, the cap and every sentence can be tested without a
// DOM.

import { errorCopy } from './error-copy.js'
import { chatLabel } from './bot-names.js'
import { isActive, isRunning as runningStatus, isWaiting } from './status-words.js'
import { FAILED, NOT_RUNNING, STOPPED, isLive, runsElsewhere } from './stop-tree.js'
import { descendantsOf } from './team.js'
import { formatList } from './i18n/index.js'

// A handful of names under the question; the rest is "and N more".
export const NAMED_CAP = 4

const WORDS = ['none', 'One', 'Two', 'Three', 'Four', 'Five', 'Six', 'Seven', 'Eight', 'Nine']

// Sentence-initial capital for the small numbers a person stops by hand.
function word(n) {
  return WORDS[n] ?? String(n)
}

/** Whether this session is doing work right now: working or waiting, in either vocabulary. */
export function isRunning(session) {
  return runningStatus(session?.status) || isWaiting(session?.status)
}

/**
 * The sessions to stop, oldest first. Its input is the daemon's session rows,
 * never a console chat record (which carries `updatedAt` only): the palette
 * passes `sessions` straight from the poll. `created_at` is when the work
 * began - the session with the smallest one has been burning the longest,
 * which is the one a person closing the laptop most wants named. Ties (and
 * rows without timestamps) fall back to the last activity, then the title, so
 * the order is stable between two polls of the same list.
 */
export function orderForStop(sessions) {
  const at = (session, key) =>
    typeof session?.[key] === 'number' && Number.isFinite(session[key]) ? session[key] : null
  const rank = (chat) => {
    const created = at(chat, 'created_at')
    if (created != null) return created
    const updated = at(chat, 'updated_at')
    return updated != null ? updated : Number.MAX_SAFE_INTEGER
  }
  return [...(sessions ?? [])].sort((a, b) => {
    const byRank = rank(a) - rank(b)
    if (byRank !== 0) return byRank
    const byUpdated = (at(a, 'updated_at') ?? 0) - (at(b, 'updated_at') ?? 0)
    if (byUpdated !== 0) return byUpdated
    return String(a?.title ?? '').localeCompare(String(b?.title ?? ''))
  })
}

// Live or about to be: the turns a stop is for.
const busy = (session) => isActive(session?.status)

// One team's members in the order a stop reaches them: its root, then each
// level under it, oldest first within a level.
function byLevel(root, below) {
  const levels = []
  for (const { session, depth } of below) levels[depth] = [...(levels[depth] ?? []), session]
  return [root, ...levels.filter(Boolean).flatMap((level) => orderForStop(level))]
}

/**
 * The teams a stop takes down, oldest root first. A root is a live chat with
 * no live chat anywhere above it: the daemon's stop of a chat walks every
 * chat under it, down ones included, so a live worker under a down one goes
 * with the live lead above both, and each chat is in exactly one team. A
 * team is everything live under its root. It is kept only when something in
 * it is busy: an idle chat, or an idle lead with idle workers, is not
 * running.
 *
 * `picked` narrows the work to some of the chats (one App's): a root is a
 * picked chat with no live picked chat above it, a team is kept only when a
 * picked member is busy, and the live chats under the root that are not
 * picked are its `others`, which the root's stop takes down too.
 */
export function stopTeams(sessions, { picked = null } = {}) {
  const list = Array.isArray(sessions) ? sessions : []
  const mine = typeof picked === 'function' ? picked : () => true
  const byId = new Map(list.map((session) => [session.id, session]))
  const counts = (session) => isLive(session) && mine(session)
  // Whether a counted chat sits anywhere above this one. A loop in the
  // links, which the daemon never makes, ends where it closes.
  const under = (session) => {
    const seen = new Set([session.id])
    for (let id = session.parent?.chat; id && !seen.has(id); id = byId.get(id)?.parent?.chat) {
      seen.add(id)
      if (counts(byId.get(id))) return true
    }
    return false
  }
  const teams = []
  for (const root of orderForStop(list.filter((session) => counts(session) && !under(session)))) {
    const below = descendantsOf(list, root.id).filter(({ session }) => isLive(session))
    const members = byLevel(root, below.filter(({ session }) => mine(session)))
    const others = orderForStop(below.filter(({ session }) => !mine(session)).map(({ session }) => session))
    if (members.some(busy)) teams.push({ root, members, others })
  }
  return teams
}

/**
 * Split the running work into the teams this console stops and the ones it
 * only names. `running` is every chat whose turn is live (the row's count);
 * `teams` are the stops to make, one per root; `stoppable` is every chat
 * those stops end, roots first; `runningHere` is the running chats this
 * computer runs itself (what a restart stops). On a computer that runs
 * chats, the running chats of a team whose root runs on another device are
 * `elsewhere`; with `everywhere`, for a console that shows the whole account, every team
 * is stopped where it runs, except one the `reachable` rule says cannot be
 * reached, whose running chats are `unreachable`.
 *
 * With `picked` (stopTeams' own), every count is of the picked chats, and
 * `others` is every chat that is not picked that the stops end as well; the
 * plan is `scoped`, so its outcome counts those apart.
 */
export function stopTargets(sessions, { thisDevice = null, everywhere = false, reachable = null, picked = null } = {}) {
  const list = Array.isArray(sessions) ? sessions : []
  const mine = typeof picked === 'function' ? picked : () => true
  const running = orderForStop(list.filter((session) => busy(session) && mine(session)))
  const teams = []
  const stoppable = []
  const others = []
  const elsewhere = []
  const unreachable = []
  for (const team of stopTeams(list, { picked })) {
    if (!everywhere && runsElsewhere(team.root.executor, thisDevice)) elsewhere.push(...team.members.filter(busy))
    else if (everywhere && typeof reachable === 'function' && !reachable(team.root)) unreachable.push(...team.members.filter(busy))
    else {
      teams.push(team)
      stoppable.push(...team.members)
      others.push(...team.others)
    }
  }
  const runningHere = running.filter((session) => !runsElsewhere(session.executor, thisDevice))
  return { running, runningHere, teams, stoppable, others, elsewhere, unreachable, scoped: typeof picked === 'function' }
}

/**
 * What the stops did, counted against the plan the question was asked on. A
 * planned chat the daemon no longer had is already gone, not a failure; a
 * chat the plan never saw (a worker spawned after the list was read) counts
 * when it was stopped or could not be, since both are facts about work that
 * was running. In a `scoped` plan such a chat, like the plan's `others`, is
 * counted as `others` rather than `stopped`: it may not be the picked work.
 * Every chat that did not stop is named with its reason.
 */
export function stopOutcome(plan, results) {
  const planned = new Map((plan?.stoppable ?? []).map((session) => [session.id, session]))
  const riders = new Map((plan?.others ?? []).map((session) => [session.id, session]))
  const said = new Map()
  for (const result of results ?? []) {
    for (const member of result?.members ?? []) if (member?.id) said.set(member.id, member)
  }
  let stopped = 0
  let others = 0
  let gone = 0
  let failed = 0
  const failures = []
  const fail = (member, session) => {
    failed += 1
    failures.push({ id: member.id, name: session ? chatLabel(session) : member.title || 'A chat', reason: member.reason ?? null })
  }
  for (const [id, session] of planned) {
    const member = said.get(id)
    if (!member || member.outcome === NOT_RUNNING) gone += 1
    else if (member.outcome === STOPPED) stopped += 1
    else fail(member, session)
  }
  for (const [id, member] of said) {
    if (planned.has(id)) continue
    if (member.outcome === STOPPED) {
      if (plan?.scoped) others += 1
      else stopped += 1
    } else if (member.outcome === FAILED) fail(member, riders.get(id) ?? null)
  }
  return { stopped, others, gone, failed, failures }
}

/**
 * Make the plan's stops, one per team and all at once, and say what they
 * did. `stopTree(rootId, { includeSelf })` is the console's own action; a
 * stop that throws counts every chat in its team as one that did not stop.
 */
export async function runStop(plan, stopTree) {
  const results = await Promise.all(
    (plan?.teams ?? []).map(async ({ root, members }) => {
      try {
        return await stopTree(root.id, { includeSelf: true })
      } catch (err) {
        const reason = errorCopy(err)
        return { members: members.map((session) => ({ id: session.id, outcome: FAILED, reason })) }
      }
    }),
  )
  return stopOutcome(plan, results)
}

/** The question: a number is what makes someone read it. */
export function stopQuestion(count) {
  return count === 1 ? 'Stop 1 chat?' : `Stop ${count} chats?`
}

/** The row under the question: what those chats are, oldest first, capped. */
export function namedChats(chats, cap = NAMED_CAP) {
  const rows = (chats ?? []).slice(0, cap).map((chat) => ({
    id: chat.id,
    // The same name every other surface prints, from the one reader (shape.js),
    // so the row under "Stop everything?" cannot call a chat something the
    // sidebar does not.
    name: chatLabel(chat),
    harness: chat.harness ?? null,
  }))
  return { rows, more: Math.max(0, (chats ?? []).length - cap) }
}

/** The chats that did not stop, with why, capped like the names above them. */
export function namedFailures(failures, cap = NAMED_CAP) {
  const rows = (failures ?? []).slice(0, cap).map((failure) => ({
    id: failure.id,
    name: failure.name,
    reason: failure.reason ?? null,
  }))
  return { rows, more: Math.max(0, (failures ?? []).length - cap) }
}

/** Said while the stops are still landing; the outcome follows. */
export function stoppingLine(count) {
  return `Stopping ${count}.`
}

/**
 * What actually happened, in one sentence per kind of outcome. A skipped
 * chat is not a failure and is not hidden: it is named as the thing that
 * kept running, because that is the fact the person needs before closing
 * the laptop.
 */
export function stopSummary({ stopped = 0, elsewhere = 0, unreachable = 0, unreachableOn = [], gone = 0, failed = 0 } = {}) {
  const parts = [stopped > 0 ? `Stopped ${stopped}.` : 'Nothing was stopped.']
  if (elsewhere === 1) parts.push('One is on another computer, so it kept running.')
  else if (elsewhere > 1) parts.push(`${word(elsewhere)} are on other computers, so they kept running.`)
  if (unreachable === 1) parts.push(`One is on ${cutOffPlace(1, unreachableOn)} so it was not stopped.`)
  else if (unreachable > 1) parts.push(`${word(unreachable)} are on ${cutOffPlace(unreachable, unreachableOn)} so they were not stopped.`)
  if (gone === 1) parts.push('One was already gone.')
  else if (gone > 1) parts.push(`${word(gone)} were already gone.`)
  if (failed === 1) parts.push('One did not answer.')
  else if (failed > 1) parts.push(`${word(failed)} did not answer.`)
  return parts.join(' ')
}

/** The palette row's right-hand sub line: how much work the command would end. */
export function runningLabel(count) {
  return count === 1 ? '1 running' : `${count} running`
}

/** One calm line for the question when some of the running chats are elsewhere. */
export function elsewhereAside(count) {
  if (count === 1) return 'One more is on another computer and will keep running.'
  if (count > 1) return `${word(count)} more are on other computers and will keep running.`
  return ''
}

// The computers that cannot be reached, by name where the names are known.
const cutOffPlace = (count, names) =>
  names.length ? `${formatList(names)}, which cannot be reached,` : `${count === 1 ? 'a computer' : 'computers'} that cannot be reached,`

/** The same, for chats on a computer this console cannot reach right now. */
export function unreachableAside(count, names = []) {
  if (count === 1) return `One more is on ${cutOffPlace(1, names)} and will not be stopped.`
  if (count > 1) return `${word(count)} more are on ${cutOffPlace(count, names)} and will not be stopped.`
  return ''
}

/** The computers these chats run on, each once: `nameOf` says one's name, null being this one. */
export function chatPlaces(chats, { thisDevice = null, nameOf }) {
  const ids = new Set((chats ?? []).map((chat) => (runsElsewhere(chat.executor, thisDevice) ? chat.executor : null)))
  return [...ids].map((id) => ({ id, name: nameOf(id) }))
}

/** Said under the question when a stop reaches past this computer. */
export function placesAside(places, count) {
  if (!places.some(({ id }) => id !== null)) return ''
  return `${count === 1 ? 'It runs' : 'They run'} on ${formatList(places.map(({ name }) => name))}.`
}
