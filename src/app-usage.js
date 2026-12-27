/** The Apps whose limits the machine can read. */
export const USAGE_APPS = ['codex', 'claude', 'grok', 'agy', 'muse']

export function accountUsage(accounts, app, id = null) {
  return accounts.find(row => row.app === app && (row.id ?? null) === id)
}

const HOURS = /^(?:(.+) )?(\d+)-hour(?: limit)?$/i
const SPAN = /^(?:(.+) )?(daily|weekly|monthly)(?: limit)?$/i
const WEEKLY_OF = /^weekly (?!limit$)(.+)$/i

/** The models a limit is for, or null for all of them, and how long it runs. A daemon before these two sends a label alone. */
function limitParts({ label, group, period }) {
  const said = String(label ?? '')
  if (period !== undefined) return { group: group || null, period: period ?? null }
  const hours = HOURS.exec(said)
  if (hours) return { group: hours[1] ?? null, period: `${hours[2]}h` }
  const span = SPAN.exec(said)
  if (span) return { group: span[1] ?? null, period: span[2].toLowerCase() }
  const weekly = WEEKLY_OF.exec(said)
  return weekly ? { group: weekly[1], period: 'weekly' } : { group: null, period: null }
}

const SPANS = { daily: ['Day', 24], weekly: ['Week', 168], monthly: ['Month', 720] }
const hoursOf = (period) => Number(/^(\d+)h$/.exec(period ?? '')?.[1]) || null
const lasts = (period) => hoursOf(period) ?? SPANS[period]?.[1] ?? Infinity

function limitName(label, group, period) {
  const hours = hoursOf(period)
  if (hours) return hours === 1 ? '1 hour' : `${hours} hours`
  if (SPANS[period]) return SPANS[period][0]
  const said = String(label ?? '')
  return (group && said.startsWith(`${group} `) ? said.slice(group.length + 1) : said) || 'Limit'
}

/** The one with the least left. Of equals, the one that lasts longest holds a person up the most. */
export function tightestLimit(windows) {
  return windows.reduce((least, w) => (!least || w.left < least.left ||
    (w.left === least.left && lasts(w.period) > lasts(least.period)) ? w : least), null)
}

/** The limits under the models they are for: those for every model first, then as the provider lists them. */
function limitGroups(windows) {
  const groups = []
  for (const w of windows) {
    const group = groups.find((g) => g.name === w.group)
    if (group) group.windows.push(w)
    else groups.push({ name: w.group, windows: [w] })
  }
  for (const group of groups) group.windows.sort((a, b) => (lasts(a.period) === lasts(b.period) ? 0 : lasts(a.period) - lasts(b.period)))
  return groups.sort((a, b) => Number(b.name === null) - Number(a.name === null))
}

const wordsOf = (text) => String(text ?? '').toLowerCase().split(/[^a-z]+/).filter(Boolean)
const SAYS_NOTHING = ['model', 'models', 'and', 'or', 'other', 'all']

/** The group a model counts against, when the names leave no doubt. */
function groupOfModel(groups, model) {
  const words = wordsOf(model)
  const fits = groups.filter((g) => g.name && wordsOf(g.name).some((word) => !SAYS_NOTHING.includes(word) && words.includes(word)))
  return fits.length === 1 ? fits[0].name : null
}

/**
 * The limit of each length that a chat on `model` meets first: those for every
 * model and those of its own group. Without knowing its group, the tightest.
 */
export function periodLimits(account, model = null) {
  const own = groupOfModel(account?.groups ?? [], model)
  const of = (period) => {
    const all = (account?.windows ?? []).filter((w) => w.period === period)
    const apply = all.filter((w) => w.group === null || w.group === own)
    return tightestLimit(apply.length ? apply : all)
  }
  const fiveHour = of('5h')
  const weekly = of('weekly')
  return { fiveHour, weekly, guessed: account?.groups.length > 1 && [fiveHour, weekly].some((w) => w?.group && w.group !== own) }
}

/** What the ring shows, in words, with the models it is about when an account has more than one set. */
function ringWords(account, { fiveHour, weekly, guessed }) {
  const shown = [fiveHour, weekly].filter(Boolean)
  if (!shown.length) return 'App usage'
  const several = account.groups.length > 1
  const shared = several && shown.every((w) => w.group === shown[0].group) ? shown[0].group : null
  const limits = shown.map((w) => `${w.name.toLowerCase()} ${w.left}% left${several && w.group && !shared ? ` (${w.group})` : ''}`)
  return `App usage${shared ? ` for ${shared}` : ''}${guessed ? ' (the lowest)' : ''}: ${limits.join(', ')}`
}

export function usageView(rows, chat, now = Date.now()) {
  const active = accountUsage(rows, chat?.harness, chat?.appAccountId)
  const accounts = rows.map(row => {
    const groups = limitGroups(row.windows
      .filter(w => Number.isFinite(w.left) && (w.reset == null || w.reset > now))
      .map(w => {
        const { group, period } = limitParts(w)
        // Providers write "Models" and "models" side by side.
        const name = limitName(w.label, group, period)
        return { ...w, group: group?.replace(/ Models$/, ' models') ?? null, period, name }
      }))
    const windows = groups.flatMap(g => g.windows)
    const weeklyMissing = ['codex', 'claude', 'agy', 'muse'].includes(row.app) && !windows.some(w => w.period === 'weekly')
    return { ...row, active: row === active, windows, groups, weeklyMissing, tightest: tightestLimit(windows) }
  }).sort((a, b) => Number(b.active) - Number(a.active))
  const selected = accounts.find(account => account.active)
  const near = periodLimits(selected, chat?.model)
  return {
    accounts,
    ring: { fiveHour: near.fiveHour?.left ?? null, weekly: near.weekly?.left ?? null },
    ringLabel: ringWords(selected, near),
  }
}

/** How long until a limit is full again: "28m", "2h 10m", "11h", "6d 16h". */
export function resetWait(reset, now = Date.now()) {
  const minutes = Math.max(1, Math.ceil((reset - now) / MINUTE))
  if (minutes < 60) return `${minutes}m`
  const hours = Math.floor(minutes / 60)
  if (hours < 24) return hours < 10 && minutes % 60 ? `${hours}h ${minutes % 60}m` : `${hours}h`
  return hours % 24 ? `${Math.floor(hours / 24)}d ${hours % 24}h` : `${hours / 24}d`
}

const MINUTE = 60_000

/** How long ago the limits were read, or null when nobody said. */
export function checkedWords(at, now = Date.now()) {
  if (!Number.isFinite(at)) return null
  const ago = Math.max(0, now - at)
  if (ago < MINUTE) return 'just now'
  if (ago < 60 * MINUTE) return `${Math.floor(ago / MINUTE)} min ago`
  if (ago < 48 * 60 * MINUTE) return `${Math.floor(ago / (60 * MINUTE))} h ago`
  return `${Math.floor(ago / (24 * 60 * MINUTE))} days ago`
}

const TROUBLE = {
  offline: 'Couldn’t connect.',
  unreached: 'Couldn’t reach the computer that runs this App.',
  stale: 'Couldn’t check the limits.',
  rate_limited: 'The provider is limiting checks for now.',
}

/** Why the limits are not fresh, and how old they are. Null when they are fresh. */
export function usageTrouble(account, now = Date.now()) {
  const why = TROUBLE[account?.status]
  if (!why) return null
  const checked = checkedWords(account.checked_at, now)
  return checked ? `${why} These are from ${checked === 'just now' ? 'a moment ago' : checked}.` : `${why} RMA will try again.`
}

const TROUBLE_NOTE = {
  offline: 'Couldn’t connect',
  unreached: 'No answer',
  stale: 'Couldn’t check',
  rate_limited: 'Checks are limited',
}

/** The same on part of a line. */
export function troubleNote(account, now = Date.now()) {
  const why = TROUBLE_NOTE[account?.status]
  if (!why) return null
  const checked = checkedWords(account.checked_at, now)
  return checked && checked !== 'just now' ? `${why}, ${checked.replace(/ ago$/, ' old')}` : why
}

/** When what is on screen was read. An account that could not be checked says its own age. */
export function readAt(accounts) {
  const known = accounts.filter((row) => Number.isFinite(row.checked_at))
  const fresh = known.filter((row) => !TROUBLE[row.status])
  const times = (fresh.length ? fresh : known).map((row) => row.checked_at)
  return times.length ? Math.min(...times) : null
}

/** What a check that never came back leaves: the limits there were, said to be old. */
export function unreachedRows(rows) {
  return Array.isArray(rows) && rows.length ? rows.map((row) => ({ ...row, status: 'unreached' })) : false
}

/** How long until the next check. An outage is asked about more often, so it is soon over here too. */
export function usageDelay(rows, open) {
  const cut = !rows || rows.some((row) => row.status === 'offline' || row.status === 'unreached')
  return cut ? 20_000 : open ? MINUTE : 5 * MINUTE
}
