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
  return { teams: payload.teams, invites: list(payload.invites), joinable: list(payload.joinable) }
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

// One list holds the people on a team and the people invited to it.
export function rosterRows(detail) {
  const members = (detail?.members ?? []).map((row) => ({ ...row, key: row.account_id, kind: 'member' }))
  const invites = (detail?.invites ?? []).map((row) => ({ ...row, key: 'invite:' + row.id, kind: 'invite' }))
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

export function filterRoster(rows, { query = '', filter = 'all' } = {}) {
  const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean)
  return rows.filter((row) => {
    if (filter === 'invited' ? row.kind !== 'invite' : row.kind === 'invite') return false
    if (filter !== 'all' && filter !== 'invited' && row.role !== filter) return false
    const text = `${row.email} ${row.role}`.toLowerCase()
    return words.every((word) => text.includes(word))
  })
}

// "Joined 3 Dec" or "Invite ends in 6 days", from Cloud seconds.
export function rowWhen(row, now = Date.now()) {
  if (row.kind === 'invite') {
    const days = Math.ceil((row.expires_at * 1000 - now) / 86400000)
    if (!Number.isFinite(days)) return 'Invited'
    return days <= 1 ? 'Invite ends today' : `Invite ends in ${days} days`
  }
  if (!Number.isFinite(row.joined_at)) return ''
  const date = new Date(row.joined_at * 1000)
  const sameYear = date.getFullYear() === new Date(now).getFullYear()
  return 'Joined ' + date.toLocaleDateString(undefined, sameYear ? { day: 'numeric', month: 'short' } : { day: 'numeric', month: 'short', year: 'numeric' })
}

// What a bulk invite did, in words, and the codes for people to be sent
// by hand. A single-address answer from an older Cloud has the same shape.
export function inviteOutcome(answer) {
  const invites = Array.isArray(answer?.invites) ? answer.invites : answer?.code ? [answer] : []
  const skipped = Array.isArray(answer?.skipped) ? answer.skipped : []
  const members = skipped.filter((row) => row.reason === 'already_member').length
  const invalid = skipped.filter((row) => row.reason === 'invalid_email').length
  const blocked = skipped.length - members - invalid
  const parts = []
  if (invites.length) parts.push(`Invited ${invites.length} ${invites.length === 1 ? 'person' : 'people'}.`)
  if (members) parts.push(`${members} already on the team.`)
  if (invalid) parts.push(`${invalid} ${invalid === 1 ? 'address was' : 'addresses were'} not valid.`)
  if (blocked) parts.push(`${blocked} had an invite you cannot change.`)
  return {
    sent: invites.length,
    text: parts.join(' ') || 'Nobody new to invite.',
    codes: invites.filter((row) => row.code).map((row) => `${row.email}\t${row.code}`).join('\n'),
  }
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

// Two letters stand in for a person or a team: the first two words of a
// name, or the first two letters of an email's local part.
export function initials(text) {
  const base = String(text ?? '').split('@')[0].trim()
  const words = base.split(/[\s._+-]+/).filter(Boolean)
  if (!words.length) return '?'
  if (words.length > 1) return ([...words[0]][0] + [...words[1]][0]).toUpperCase()
  return [...words[0]].slice(0, 2).join('').toUpperCase()
}

// A team keeps the same colour on every device, because it comes from the id.
const HUES = [214, 158, 38, 274, 332, 192]
export function teamHue(key) {
  let hash = 0
  for (const char of String(key ?? '')) hash = (hash * 31 + char.codePointAt(0)) >>> 0
  return HUES[hash % HUES.length]
}

export function roleLabel(role) {
  const text = String(role ?? '')
  return text ? text[0].toUpperCase() + text.slice(1) : ''
}

export function standing(role) {
  if (role === 'owner') return 'You own this team'
  if (role === 'admin') return 'You’re an admin'
  if (role === 'viewer') return 'You can view this team'
  if (role === 'member') return 'You’re a member'
  return ''
}
