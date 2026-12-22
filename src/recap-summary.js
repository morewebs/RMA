import { harnessLabel } from './harness-names.js'
import { N_, t } from './i18n/index.js'

const DAYS = [N_('Monday'), N_('Tuesday'), N_('Wednesday'), N_('Thursday'), N_('Friday'), N_('Saturday'), N_('Sunday')]
const OUTSIDE_NAMES = new Map([
  ['amp', 'Amp'],
  ['antigravity', 'Antigravity'],
  ['claude-desktop', 'Claude Desktop'],
  ['copilot', 'GitHub Copilot CLI'],
  ['cursor', 'Cursor'],
  ['gemini', 'Gemini CLI'],
  ['hermes', 'Hermes'],
  ['muse', 'Muse Code'],
])

export const RECAP_HOUR = 8

export function addDays(date, count) {
  // Move on the local calendar, not by a fixed number of seconds. The week
  // containing a clock change still ends at the next local Monday.
  const next = new Date(date)
  next.setDate(next.getDate() + count)
  next.setHours(0, 0, 0, 0)
  return next
}

const weekday = (date) => (date.getDay() + 6) % 7
export const mondayOf = (date) => addDays(date, -weekday(date))
export const previousWeekStart = (now) => addDays(mondayOf(now), -7)

export function dayKey(date) {
  const pad = (part) => String(part).padStart(2, '0')
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`
}

export function shouldAutoShow(now, lastShownWeek) {
  return weekday(now) === 0 && now.getHours() >= RECAP_HOUR && dayKey(now) !== lastShownWeek
}

export function mergedSeconds(turns) {
  const ordered = turns.filter(({ start, end }) => end > start).sort((a, b) => a.start - b.start)
  let seconds = 0
  let coveredUntil = -Infinity
  for (const { start, end } of ordered) {
    const uncoveredFrom = Math.max(start, coveredUntil)
    if (end > uncoveredFrom) seconds += end - uncoveredFrom
    coveredUntil = Math.max(coveredUntil, end)
  }
  return seconds
}

export function appName(id) {
  if (!id) return null
  const known = harnessLabel(id)
  return known !== id ? known : (OUTSIDE_NAMES.get(id) ?? id[0].toUpperCase() + id.slice(1))
}

function addVote(counts, key) {
  counts.set(key, (counts.get(key) ?? 0) + 1)
}

function leader(counts, order) {
  let key = null
  let count = 0
  for (const [candidate, votes] of counts) {
    if (votes > count || (votes === count && order(candidate, key) < 0)) {
      key = candidate
      count = votes
    }
  }
  return key
}

const compareName = (a, b) => a.localeCompare(b)
const compareDay = (a, b) => a - b

// Only starts determine week membership. A turn that runs across midnight
// remains whole, and parallel work is counted once in the wall-time total.
export function summarize(history, weekStart) {
  const from = +weekStart / 1000
  const until = +addDays(weekStart, 7) / 1000
  const inWeek = (time) => from <= time && time < until
  const turns = (history.turns ?? []).filter(({ start }) => inWeek(start))
  if (!turns.length) return null

  const days = new Map()
  const apps = new Map()
  const projects = new Map()
  const result = {
    weekStart,
    weekEnd: new Date((until - 1) * 1000),
    totalMinutes: Math.floor(mergedSeconds(turns) / 60),
    turnCount: turns.length,
    filesChanged: 0,
    linesAdded: 0,
    linesRemoved: 0,
    commandsRun: 0,
    questions: 0,
    permissionsAllowed: 0,
    permissionsDenied: 0,
  }
  let longest = 0
  for (const turn of turns) {
    result.filesChanged += turn.files_changed ?? 0
    result.linesAdded += turn.lines_added ?? 0
    result.linesRemoved += turn.lines_removed ?? 0
    result.commandsRun += turn.commands_run ?? 0
    result.questions += turn.questions ?? 0
    longest = Math.max(longest, turn.end - turn.start)
    if (turn.app) addVote(apps, turn.app)
    if (turn.project) addVote(projects, turn.project)
    addVote(days, weekday(new Date(turn.start * 1000)))
  }
  for (const { date, decision } of history.decisions ?? []) {
    if (!inWeek(date)) continue
    if (decision === 'allow' || decision === 'always') result.permissionsAllowed++
    else if (decision === 'deny') result.permissionsDenied++
  }
  const topAppId = leader(apps, compareName)
  const busiest = DAYS[leader(days, compareDay)]
  return {
    ...result,
    topAppId,
    topApp: appName(topAppId),
    topProject: leader(projects, compareName),
    busiestDay: busiest ? t(busiest) : null,
    longestTurnMinutes: Math.floor(longest / 60),
  }
}

export function formatDuration(minutes) {
  const hours = Math.floor(minutes / 60)
  const rest = minutes % 60
  if (!hours) return t('{n}m', { n: rest })
  return rest ? t('{h}h {m}m', { h: hours, m: rest }) : t('{n}h', { n: hours })
}

export function formatCount(count) {
  if (count < 10_000) return count.toLocaleString('en-US')
  return `${(count / 1000).toFixed(count < 100_000 ? 1 : 0)}k`
}

export function weekRangeLabel({ weekStart, weekEnd }, locale) {
  const format = new Intl.DateTimeFormat(locale, { month: 'short', day: 'numeric' })
  return `${format.format(weekStart)} - ${format.format(weekEnd)}`
}
