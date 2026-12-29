import { relativeTime } from './relative-time.js'

// Pure rules for Teams: who may do what, how the roster is read and
// filtered, and how answers from older daemons and Cloud servers read.

export const ROLES = ['owner', 'admin', 'member', 'viewer']

// The roles someone can invite people as. Nobody is invited straight in as
// an owner: ownership is given to someone already on the team.
export function teamRoles(role) {
  if (role === 'owner') return ['member', 'viewer', 'admin']
  if (role === 'admin') return ['member', 'viewer']
  return []
}

export function manages(actor, target) {
  return actor === 'owner' && target !== 'owner' ||
    actor === 'admin' && (target === 'member' || target === 'viewer')
}

// The roles a person can give one row. An owner can give any role,
// another owner included; the Cloud keeps the last owner.
export function roleChoices(actor, target, owners = 1) {
  if (actor === 'owner') return target === 'owner' && owners <= 1 ? [] : ROLES
  if (actor === 'admin' && manages(actor, target)) return ['member', 'viewer']
  return []
}

export function mayRemove(self, actor, row, owners = 1) {
  const you = row.email.toLowerCase() === self?.toLowerCase()
  if (row.role === 'owner') return owners > 1 && (you || actor === 'owner')
  return you || manages(actor, row.role)
}

export function teamChoice(teams, requested) {
  return teams.find((team) => team.id === requested) ?? teams[0] ?? null
}

const named = (row) => row && typeof row.id === 'string' && typeof (row.name ?? row.team_name) === 'string'

// The directory: your teams, invitations addressed to your verified email,
// and teams your verified company domain may join. An older Cloud sends
// only the teams.
export function directoryAnswer(payload) {
  if (!Array.isArray(payload?.teams) || payload.teams.some((team) => !named(team))) {
    throw new Error('The team directory returned an incomplete response.')
  }
  const list = (value) => Array.isArray(value) ? value.filter(named) : []
  return {
    teams: payload.teams, invites: list(payload.invites), joinable: list(payload.joinable),
    // The account's own email, and whether it is known to be theirs. An older
    // Cloud says neither, so only a plain false asks for proof.
    email: typeof payload.email === 'string' ? payload.email : null,
    unverified: payload.email_verified === false,
    // Teams is for accounts that have it. An older Cloud says nothing, and
    // lets everyone start one.
    canCreate: payload.can_create !== false,
  }
}

export function teamAnswer(payload) {
  return directoryAnswer(payload).teams
}

// A route this daemon or Cloud server does not have yet. The daemon refuses
// unknown Teams routes by name; an older Cloud answers 404, 405 or 422.
export function needsUpdate(error) {
  if (error?.status === 404 && /unknown teams action/i.test(error?.message ?? '')) return 'daemon'
  if ([404, 405, 422].includes(error?.status) && (!error?.code || error.code === 'refused')) return 'cloud'
  return null
}

// The account sign-in ended. The device keeps its own credential, so it can
// still be online; only signing in again brings Teams back.
export const signInRefused = (error) => error?.status === 401

export function teamsProblem(error, listing = false) {
  if (error?.status === 404 && listing) return 'Teams is not available on this Cloud server yet.'
  return error?.message || 'Could not reach RMA Teams. Try again.'
}

// The words for a newer control that failed: an older daemon or Cloud
// server says so plainly instead of in its own routing terms.
export function changeProblem(error) {
  const missing = needsUpdate(error)
  if (missing === 'daemon') return 'Update RMA on this machine to use this.'
  if (missing === 'cloud') return 'RMA Cloud does not offer this yet. Try again after it updates.'
  return teamsProblem(error)
}

// Emails pasted from anywhere: a spreadsheet column, a mail header with
// names, or a comma list. Each address once, lowercased.
const EMAIL = /^[^\s@<>"',;]+@[^\s@<>"',;]+\.[^\s@<>"',;]+$/
export function parseEmails(text) {
  const emails = []
  const invalid = []
  const seen = new Set()
  // Names appear beside addresses only in a mail header's "Name <address>".
  const header = /<[^>]+@[^>]+>/.test(String(text ?? ''))
  for (const raw of String(text ?? '').split(/[\s,;]+/)) {
    const token = raw.replace(/^[<("']+|[>)"'.:]+$/g, '').trim()
    if (!token) continue
    if (!token.includes('@')) {
      // A display name beside an address, like "Ana Lima <ana@acme.dev>".
      if (header && /^[\p{L}\p{M}.'-]+$/u.test(token)) continue
      invalid.push(token)
      continue
    }
    const email = token.toLowerCase()
    if (!EMAIL.test(email) || email.length > 254) invalid.push(token)
    else if (!seen.has(email)) {
      seen.add(email)
      emails.push(email)
    }
  }
  return { emails, invalid }
}

// What someone was sent: a code, or the whole link around one.
export const joinCode = (text) => String(text ?? '').trim().split('#').pop().trim()

// One list holds the people on a team and the people invited to it.
export function rosterRows(detail) {
  const members = (detail?.members ?? []).map((row) => ({ ...row, key: row.account_id, kind: 'member' }))
  const invites = [
    ...(detail?.invites ?? []),
    ...(detail?.expired_invites ?? []).map((row) => ({ ...row, expired: true })),
  ].map((row) => ({ ...row, key: 'invite:' + row.id, kind: 'invite' }))
  return [...members, ...invites]
}

export function rosterCounts(rows) {
  const counts = { all: 0, owner: 0, admin: 0, member: 0, viewer: 0, invited: 0 }
  for (const row of rows) {
    if (row.kind === 'invite') counts.invited += 1
    else {
      counts.all += 1
      if (row.role in counts) counts[row.role] += 1
    }
  }
  return counts
}

// A team this small is read whole, with its invitations under its people.
// Past it, search, filters, sorting and selection earn their place.
export const SCAN_LIMIT = 12

export function filterRoster(rows, { query = '', filter = 'all' } = {}) {
  const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean)
  return rows.filter((row) => {
    if (filter === 'invited' ? row.kind !== 'invite' : row.kind === 'invite') return false
    if (filter !== 'all' && filter !== 'invited' && row.role !== filter) return false
    const text = `${row.email} ${row.role}`.toLowerCase()
    return words.every((word) => text.includes(word))
  })
}

// Where an invitation stands. "Emailed" is said only once the Cloud says it
// sent one; an older Cloud sends none and says nothing about it.
const NOT_MAILED = {
  failed: 'Not emailed',
  limit: 'Not emailed, daily limit reached',
  unverified: 'Not emailed, verify your email first',
  off: 'Not emailed',
}

export function inviteState(row, now = Date.now()) {
  if (row.expired) return 'Invitation expired'
  if (row.mail === 'queued') return 'Invited. Sending email'
  if (row.mail in NOT_MAILED) return `Invited. ${NOT_MAILED[row.mail]}`
  if (expiringSoon(row, now)) return `Invited. ${inviteEnds(row, now)}`
  if (row.mail === 'sent') return `Invited. Emailed ${Number.isFinite(row.mailed_at) ? relativeTime(row.mailed_at * 1000, now) : ''}`.trim()
  return ['Invited.', inviteEnds(row, now)].filter(Boolean).join(' ')
}

export const inviteStuck = (row) => Boolean(row.expired || row.mail in NOT_MAILED)

// What each role may do, from the rules the Cloud enforces.
export const ROLE_DETAIL = {
  owner: 'Everything, including the domain and deleting the team',
  admin: 'Invites people, manages members and viewers, edits team Apps',
  member: 'Shares chats, and reads and continues the ones others share',
  viewer: 'Reads the chats others share',
}

// The roster's order. People on the team come first, then invitations, and
// each column sorts within those two groups. Ties fall back to the email.
const SORT_START = { person: 'asc', role: 'asc', joined: 'desc' }
export const DEFAULT_SORT = { key: 'role', dir: 'asc' }

export function nextSort(sort, key) {
  if (sort?.key === key) return { key, dir: sort.dir === 'asc' ? 'desc' : 'asc' }
  return { key, dir: SORT_START[key] ?? 'asc' }
}

export function sortRoster(rows, { key = DEFAULT_SORT.key, dir = DEFAULT_SORT.dir } = {}) {
  const rank = (role) => {
    const at = ROLES.indexOf(role)
    return at < 0 ? ROLES.length : at
  }
  const when = (row) => Number(row.kind === 'invite' ? row.expires_at : row.joined_at) || 0
  const compare = {
    person: (a, b) => a.email.localeCompare(b.email),
    role: (a, b) => rank(a.role) - rank(b.role),
    joined: (a, b) => when(a) - when(b),
  }[key] ?? (() => 0)
  const sign = dir === 'desc' ? -1 : 1
  return [...rows].sort((a, b) =>
    (a.kind === b.kind ? 0 : a.kind === 'invite' ? 1 : -1) || sign * compare(a, b) || a.email.localeCompare(b.email))
}

// "Nov 23, 2025": one shape down the whole column.
export function joinedDate(row, locale) {
  if (!Number.isFinite(row?.joined_at)) return ''
  return new Date(row.joined_at * 1000).toLocaleDateString(locale, { month: 'short', day: 'numeric', year: 'numeric' })
}

const daysLeft = (row, now) => Math.ceil((row?.expires_at * 1000 - now) / 86400000)

export function inviteEnds(row, now = Date.now()) {
  const days = daysLeft(row, now)
  if (!Number.isFinite(days)) return ''
  if (days < 0) return 'Ended'
  return days <= 1 ? 'Ends today' : `Ends in ${days} days`
}

export function expiringSoon(row, now = Date.now()) {
  const days = daysLeft(row, now)
  return Number.isFinite(days) && days <= 2
}

// Everyone on the team and everyone invited, for a spreadsheet. A cell that
// starts like a formula is quoted, so a spreadsheet shows it as text.
function csvCell(value) {
  let text = String(value ?? '')
  if (/^[=+\-@\t\r]/.test(text)) text = "'" + text
  return /[",\r\n]/.test(text) ? `"${text.replace(/"/g, '""')}"` : text
}

export function rosterCsv(rows) {
  const day = (seconds) => Number.isFinite(seconds) ? new Date(seconds * 1000).toISOString().slice(0, 10) : ''
  const lines = rows.map((row) => [
    row.email, row.role, row.kind === 'invite' ? 'invited' : 'member',
    row.kind === 'invite' ? '' : day(row.joined_at), row.kind === 'invite' ? day(row.expires_at) : '',
  ])
  return [['email', 'role', 'status', 'joined', 'invite_ends'], ...lines].map((cells) => cells.map(csvCell).join(',')).join('\r\n') + '\r\n'
}

export function csvFileName(name, date = new Date()) {
  const slug = String(name ?? '').toLowerCase().replace(/[^\p{L}\p{N}]+/gu, '-').replace(/^-+|-+$/g, '') || 'team'
  return `${slug}-members-${date.toISOString().slice(0, 10)}.csv`
}

// The addresses in a dropped file, wherever they sit in it: a spreadsheet
// export with names and other columns gives up only its emails.
export function emailsInText(text) {
  const found = String(text ?? '').match(/[^\s@<>"',;:()[\]]+@[^\s@<>"',;:()[\]]+\.[^\s@<>"',;:()[\]]+/g) ?? []
  return parseEmails(found.join('\n')).emails
}

// Inviting the same people again, each with their own role, emails them again
// and gives them 7 more days. It takes one request for many people, and every
// Cloud and daemon knows it.
export function renewParts(invites, size = 200) {
  const byRole = new Map()
  for (const row of invites) {
    if (!byRole.has(row.role)) byRole.set(row.role, [])
    byRole.get(row.role).push(row.email)
  }
  const parts = []
  for (const [role, emails] of byRole) {
    for (let start = 0; start < emails.length; start += size) parts.push({ role, emails: emails.slice(start, start + size) })
  }
  return parts
}

const people = (count) => `${count} ${count === 1 ? 'person' : 'people'}`

// What inviting did, in words, and what is left to hand over: links for the
// people who were not emailed, or codes from a Cloud that sends no email.
export function inviteOutcome(answer, { verb = 'Invited' } = {}) {
  const invites = Array.isArray(answer?.invites) ? answer.invites : answer?.code ? [answer] : []
  const skipped = Array.isArray(answer?.skipped) ? answer.skipped : []
  const members = skipped.filter((row) => row.reason === 'already_member').length
  const invalid = skipped.filter((row) => row.reason === 'invalid_email').length
  const blocked = skipped.length - members - invalid
  const byCode = invites.filter((row) => row.code && !row.url)
  const byLink = invites.filter((row) => row.url && row.mail in NOT_MAILED)
  const parts = []
  if (invites.length) parts.push(`${verb} ${invites.length === 1 ? invites[0].email : people(invites.length)}.`)
  if (members) parts.push(`${members} already on the team.`)
  if (invalid) parts.push(`${invalid} ${invalid === 1 ? 'address was' : 'addresses were'} not valid.`)
  if (blocked) parts.push(`${blocked} had an invite you cannot change.`)
  if (byLink.length) {
    const why = NOT_MAILED[byLink[0].mail].split(', ')[1]
    parts.push(`${byLink.length === invites.length ? 'Not' : `${byLink.length} not`} emailed${why ? `, ${why}` : ''}. Send the ${byLink.length === 1 ? 'link' : 'links'} yourself.`)
  }
  if (byCode.length) parts.push(`Send ${byCode.length === 1 ? 'them the code. They join' : 'each person their code. They join'} in Teams, with Join with a code.`)
  if (answer?.stopped) parts.push(`The rest were not invited: ${answer.stopped}`)
  const lines = (rows, key) => rows.length === 1 && invites.length === 1 ? rows[0][key] : rows.map((row) => `${row.email}\t${row[key]}`).join('\n')
  const copy = byCode.length ? { label: byCode.length === 1 ? 'Copy code' : 'Copy codes', text: lines(byCode, 'code') }
    : byLink.length ? { label: byLink.length === 1 ? 'Copy link' : 'Copy links', text: lines(byLink, 'url') }
      : null
  return { sent: invites.length, text: parts.join(' ') || 'Nobody new to invite.', copy }
}

export function batchOutcome(answer, verb) {
  const changed = answer?.changed?.length ?? 0
  const skipped = answer?.skipped?.length ?? 0
  const head = `${verb} ${changed} ${changed === 1 ? 'person' : 'people'}.`
  const said = skipped ? `${head} ${skipped} could not be changed with your role.` : head
  return answer?.stopped ? `${said} The rest were not changed: ${answer.stopped}` : said
}

// The Cloud takes up to 500 people in one change. A larger selection, such
// as everyone on a big team, goes in parts of 200.
export const BATCH_PART = 200

export function batchParts(body, size = BATCH_PART) {
  const { account_ids: accounts = [], invite_ids: invites, ...change } = body
  const ids = [...accounts.map((id) => ['account_ids', id]), ...(invites ?? []).map((id) => ['invite_ids', id])]
  const parts = []
  for (let start = 0; start < ids.length; start += size) {
    const part = { ...change, account_ids: [], ...(invites ? { invite_ids: [] } : {}) }
    for (const [key, id] of ids.slice(start, start + size)) part[key].push(id)
    parts.push(part)
  }
  return parts
}

export function mergeBatches(answers) {
  return {
    changed: answers.flatMap((answer) => answer?.changed ?? []),
    skipped: answers.flatMap((answer) => answer?.skipped ?? []),
  }
}

// How a team signs in to an App. Guidance only: the credential itself stays
// with each person or their company, never with RMA.
export const APP_METHODS = {
  personal: { name: 'Each person signs in', hint: 'Everyone uses their own account.' },
  company_plan: { name: 'Company plan', hint: 'People sign in with a seat on the company’s plan.' },
  api_key: { name: 'Company API key', hint: 'People add a key the company gives them.' },
  gateway: { name: 'Company gateway', hint: 'The App runs through the company’s model endpoint.' },
  bedrock: { name: 'Amazon Bedrock', hint: 'Through the company’s AWS account.' },
  vertex: { name: 'Google Vertex AI', hint: 'Through the company’s Google Cloud project.' },
  other: { name: 'Other', hint: 'Follow the note.' },
}

const METHODS_BY_APP = {
  claude: ['company_plan', 'personal', 'api_key', 'gateway', 'bedrock', 'vertex', 'other'],
  codex: ['company_plan', 'personal', 'api_key', 'gateway', 'other'],
  agy: ['company_plan', 'personal', 'vertex', 'other'],
}

export function methodsFor(app) {
  return METHODS_BY_APP[app] ?? ['personal', 'api_key', 'gateway', 'other']
}

export function methodName(method) {
  return APP_METHODS[method]?.name ?? 'Other'
}

export function safeLink(url) {
  return typeof url === 'string' && /^https:\/\/[^\s]+$/.test(url) ? url : null
}

// Team guidance first, recommended before the rest, each with the App's
// state on the machine in front of you when that is known.
export function guideRows(guides, harnesses) {
  const byId = new Map((harnesses ?? []).map((row) => [row.id, row]))
  return [...(guides ?? [])]
    .sort((a, b) => Number(b.recommended !== false) - Number(a.recommended !== false) || a.app.localeCompare(b.app))
    .map((guide) => {
      const app = byId.get(guide.app)
      const state = !app ? 'unknown' : !app.available ? 'missing' : app.signed_in === false ? 'signed-out' : 'ready'
      return { ...guide, state }
    })
}

export function stateWords(state) {
  if (state === 'ready') return 'Ready on this machine'
  if (state === 'signed-out') return 'Not signed in on this machine'
  if (state === 'missing') return 'Not installed on this machine'
  return ''
}

export function offerCount(state) {
  return (state?.invites?.length ?? 0) + (state?.joinable?.length ?? 0)
}

export function roleLabel(role) {
  const text = String(role ?? '')
  return text ? text[0].toUpperCase() + text.slice(1) : ''
}
