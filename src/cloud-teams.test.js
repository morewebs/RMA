import { test } from 'node:test'
import assert from 'node:assert/strict'
import {
  BATCH_PART, batchOutcome, batchParts, changeProblem, directoryAnswer, filterRoster, guideRows, initials, inviteOutcome, mayRemove,
  mergeBatches, methodsFor, needsUpdate, offerCount, parseEmails, roleChoices, roleLabel, rosterCounts, rosterRows, rowWhen,
  safeLink, standing, teamAnswer, teamChoice, teamHue, teamRoles, teamsProblem,
} from './cloud-teams.js'

test('only the owner can grant administrator access, and the last owner stays', () => {
  assert.deepEqual(teamRoles('owner'), ['member', 'viewer', 'admin'])
  assert.deepEqual(teamRoles('admin'), ['member', 'viewer'])
  assert.deepEqual(teamRoles('viewer'), [])
  const self = 'someone@example.test'
  assert.equal(mayRemove(self, 'owner', { email: self, role: 'owner' }), false)
  assert.equal(mayRemove(self, 'owner', { email: self, role: 'owner' }, 2), true)
  assert.equal(mayRemove(self, 'owner', { email: 'co@example.test', role: 'owner' }, 2), true)
  assert.equal(mayRemove(self, 'admin', { email: 'co@example.test', role: 'owner' }, 2), false)
  assert.equal(mayRemove(self, 'admin', { email: 'other@example.test', role: 'admin' }), false)
  assert.equal(mayRemove(self, 'viewer', { email: self, role: 'viewer' }), true)
})

test('roles change in place within what each role manages', () => {
  assert.deepEqual(roleChoices('owner', 'member'), ['owner', 'admin', 'member', 'viewer'])
  assert.deepEqual(roleChoices('owner', 'owner', 1), [])
  assert.deepEqual(roleChoices('owner', 'owner', 2), ['owner', 'admin', 'member', 'viewer'])
  assert.deepEqual(roleChoices('admin', 'viewer'), ['member', 'viewer'])
  assert.deepEqual(roleChoices('admin', 'admin'), [])
  assert.deepEqual(roleChoices('member', 'viewer'), [])
})

test('the directory carries invitations and joinable teams, and an older Cloud sends only teams', () => {
  assert.throws(() => directoryAnswer(null), /incomplete response/)
  assert.deepEqual(teamAnswer({ teams: [] }), [])
  assert.deepEqual(directoryAnswer({ teams: [] }), { teams: [], invites: [], joinable: [] })
  const full = directoryAnswer({
    teams: [{ id: 'a', name: 'A' }],
    invites: [{ id: 'i', team_name: 'B' }, { broken: true }],
    joinable: [{ id: 'c', name: 'C' }],
  })
  assert.equal(full.invites.length, 1)
  assert.equal(offerCount(full), 2)
  assert.match(teamsProblem({ status: 404 }, true), /not available/)
})

test('a control an older daemon or Cloud lacks says which one to update', () => {
  assert.equal(needsUpdate({ status: 404, message: 'Unknown Teams action.' }), 'daemon')
  assert.equal(needsUpdate({ status: 405, code: 'refused' }), 'cloud')
  assert.equal(needsUpdate({ status: 422 }), 'cloud')
  assert.equal(needsUpdate({ status: 404, code: 'team_not_found', message: 'This team is not available to you.' }), null)
  assert.match(changeProblem({ status: 404, message: 'Unknown Teams action.' }), /Update RMA/)
  assert.equal(changeProblem({ status: 409, code: 'last_owner', message: 'A team needs an owner.' }), 'A team needs an owner.')
})

test('pasted emails come from any list, once each, and the rest is reported', () => {
  const pasted = 'Ana Lima <Ana@Acme.dev>, bo@acme.dev; bo@acme.dev\n"cy@acme.dev"\tnot_an_email  dee@acme'
  assert.deepEqual(parseEmails(pasted), {
    emails: ['ana@acme.dev', 'bo@acme.dev', 'cy@acme.dev'],
    invalid: ['not_an_email', 'dee@acme'],
  })
  assert.deepEqual(parseEmails('ana@acme.dev, Lima'), { emails: ['ana@acme.dev'], invalid: ['Lima'] })
  assert.deepEqual(parseEmails(''), { emails: [], invalid: [] })
  const column = Array.from({ length: 300 }, (_, n) => `person${n}@acme.dev`).join('\n')
  assert.equal(parseEmails(column).emails.length, 300)
})

test('one roster holds people and invitations, filtered and searched', () => {
  const rows = rosterRows({
    members: [
      { account_id: '1', email: 'lead@acme.dev', role: 'owner', joined_at: 1 },
      { account_id: '2', email: 'ana@acme.dev', role: 'admin', joined_at: 2 },
      { account_id: '3', email: 'bo@acme.dev', role: 'member', joined_at: 3 },
    ],
    invites: [{ id: 'x', email: 'cy@acme.dev', role: 'member', expires_at: 10 }],
  })
  assert.deepEqual(rosterCounts(rows), { all: 3, owner: 1, admin: 1, member: 1, viewer: 0, invited: 1 })
  assert.deepEqual(filterRoster(rows).map((row) => row.key), ['1', '2', '3'])
  assert.deepEqual(filterRoster(rows, { filter: 'invited' }).map((row) => row.key), ['invite:x'])
  assert.deepEqual(filterRoster(rows, { filter: 'admin' }).map((row) => row.key), ['2'])
  assert.deepEqual(filterRoster(rows, { query: '  BO ' }).map((row) => row.key), ['3'])
  assert.deepEqual(filterRoster(rows, { query: 'acme member' }).map((row) => row.key), ['3'])
})

test('rows say when someone joined and when an invite ends', () => {
  const now = Date.UTC(2026, 11, 17)
  assert.equal(rowWhen({ kind: 'invite', expires_at: now / 1000 + 6 * 86400 }, now), 'Invite ends in 6 days')
  assert.equal(rowWhen({ kind: 'invite', expires_at: now / 1000 + 3600 }, now), 'Invite ends today')
  assert.match(rowWhen({ kind: 'member', joined_at: Date.UTC(2026, 11, 3) / 1000 }, now), /^Joined /)
  assert.equal(rowWhen({ kind: 'member' }, now), '')
})

test('a bulk invite reports what it did and hands over codes for manual delivery', () => {
  const outcome = inviteOutcome({
    invites: [{ email: 'a@x.dev', code: 'ori_1' }, { email: 'b@x.dev', code: 'ori_2' }],
    skipped: [{ reason: 'already_member' }, { reason: 'invalid_email' }, { reason: 'invalid_email' }],
  })
  assert.equal(outcome.text, 'Invited 2 people. 1 already on the team. 2 addresses were not valid.')
  assert.equal(outcome.codes, 'a@x.dev\tori_1\nb@x.dev\tori_2')
  assert.equal(inviteOutcome({ email: 'a@x.dev', code: 'ori_1' }).sent, 1)
  assert.equal(inviteOutcome({ invites: [], skipped: [] }).text, 'Nobody new to invite.')
  assert.equal(batchOutcome({ changed: ['1', '2'], skipped: [{}] }, 'Removed'), 'Removed 2 people. 1 could not be changed with your role.')
})

test('a selection of everyone on a large team goes in parts the Cloud accepts', () => {
  const accounts = Array.from({ length: 999 }, (_, i) => `a${i}`)
  const invites = Array.from({ length: 41 }, (_, i) => `i${i}`)
  const parts = batchParts({ account_ids: accounts, invite_ids: invites, remove: true })
  assert.equal(parts.length, 6)
  assert.ok(parts.every((part) => part.account_ids.length + part.invite_ids.length <= BATCH_PART && part.remove === true))
  assert.deepEqual(parts.flatMap((part) => part.account_ids), accounts)
  assert.deepEqual(parts.flatMap((part) => part.invite_ids), invites)
  const roles = batchParts({ account_ids: accounts.slice(0, 250), role: 'viewer' })
  assert.deepEqual(roles.map((part) => [part.account_ids.length, part.role, 'invite_ids' in part]), [[200, 'viewer', false], [50, 'viewer', false]])
  assert.deepEqual(batchParts({ account_ids: ['a'], role: 'member' }), [{ role: 'member', account_ids: ['a'] }])
  const merged = mergeBatches([{ changed: ['a'], skipped: [] }, { changed: ['b'], skipped: [{ id: 'c', reason: 'forbidden' }] }])
  assert.deepEqual(merged, { changed: ['a', 'b'], skipped: [{ id: 'c', reason: 'forbidden' }] })
  assert.equal(batchOutcome({ ...merged, stopped: 'Could not reach RMA Teams. Try again.' }, 'Changed'),
    'Changed 2 people. 1 could not be changed with your role. The rest were not changed: Could not reach RMA Teams. Try again.')
})

test('App guidance offers the ways each App can sign in, and only https links', () => {
  assert.ok(methodsFor('claude').includes('bedrock'))
  assert.ok(!methodsFor('codex').includes('bedrock'))
  assert.deepEqual(methodsFor('some-plugin'), ['personal', 'api_key', 'gateway', 'other'])
  assert.equal(safeLink('https://llm.acme.dev'), 'https://llm.acme.dev')
  assert.equal(safeLink('javascript:alert(1)'), null)
  assert.equal(safeLink('http://llm.acme.dev'), null)
  const rows = guideRows(
    [{ app: 'codex', method: 'gateway', recommended: false }, { app: 'claude', method: 'company_plan' }, { app: 'pi', method: 'personal' }],
    [{ id: 'claude', available: true, signed_in: true }, { id: 'codex', available: true, signed_in: false }, { id: 'pi', available: false }],
  )
  assert.deepEqual(rows.map((row) => [row.app, row.state]), [['claude', 'ready'], ['pi', 'missing'], ['codex', 'signed-out']])
})

test('the active team falls back only to a membership still present', () => {
  const teams = [{ id: 'other' }, { id: 'current' }]
  assert.equal(teamChoice(teams, 'current').id, 'current')
  assert.equal(teamChoice(teams, 'removed').id, 'other')
  assert.equal(teamChoice([], 'removed'), null)
})

test('people and teams get two-letter marks from their names or email', () => {
  assert.equal(initials('me@moreweb.space'), 'ME')
  assert.equal(initials('jane.doe@example.test'), 'JD')
  assert.equal(initials('moreweb Team'), 'MT')
  assert.equal(initials('x'), 'X')
  assert.equal(initials(''), '?')
  assert.equal(initials(null), '?')
})

test('a team keeps one colour, and roles read as plain words', () => {
  assert.equal(teamHue('product'), teamHue('product'))
  assert.equal(typeof teamHue(undefined), 'number')
  assert.equal(roleLabel('admin'), 'Admin')
  assert.equal(roleLabel(undefined), '')
  assert.match(standing('owner'), /own this team/)
  assert.equal(standing('stranger'), '')
})
