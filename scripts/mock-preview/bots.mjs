import { randomUUID } from 'node:crypto'
import { createBotFromTemplate } from '../../src/bots.js'

// Bots for the preview: the routes Bots calls, over bots kept in memory, and
// the chats of the `bots` scenario. The chats themselves stay in backend.mjs.

const MINUTE = 60_000
const HOUR = 60 * MINUTE
const DAY = 24 * HOUR

// A version of a bot's memory as a machine lists it: when, how big, no text.
let versions = 0
const versionOf = (content, at) => {
  const timestamp = `${new Date(at).toISOString().slice(0, 19).replace(/[-:]/g, '')}Z`
  versions += 1
  return { id: `${timestamp}-${versions}.md`, timestamp, seq: versions, size_bytes: Buffer.byteLength(content) }
}
const versionText = new Map()
const keepVersion = (content, at = Date.now()) => {
  const version = versionOf(content, at)
  versionText.set(version.id, content)
  return version
}

/** The `bots` scenario: what each bot has said, done alone and is waiting for. */
export function botsScenario({ session, now }) {
  const bot = (template, extra = {}, config = {}) => {
    const made = createBotFromTemplate(template, { ...extra, now })
    Object.assign(made.config, { harness_id: 'claude', app_account_id: null }, config)
    return Object.assign(made, { suggestions: [], automations: [], threads: [], questions: [] })
  }
  const scout = bot(null, { id: 'scout', name: 'Scout' }, { avatar: '@02', created_at: now - 40 * DAY })
  scout.soul_md = 'You look things up for me. Say where each fact comes from, and say so when you are not sure.'
  scout.memory_md = 'Prefers short answers with a link.\nThe launch is on 14 January.\n'
  scout.memory_history = [keepVersion('Prefers short answers with a link.\n', now - 2 * DAY), keepVersion('', now - 9 * DAY)]
  const reviewer = bot('pr-reviewer', { id: 'pr-reviewer', name: 'PR Reviewer' }, { created_at: now - 30 * DAY })
  reviewer.connectors = { connectors: [{ kind: 'github', enabled: true, app_credential_ref: 'openremote/bots/pr-reviewer/github-app_credential', repositories: ['preview/rma'], events: ['pull_request'] }] }
  reviewer.questions = [{
    id: 'question-1', question: 'Should I also review drafts?', suggested_replies: ['Yes, all of them', 'Only when I ask'],
    status: 'open', created_at: now - 50 * MINUTE,
  }]
  const digest = bot('morning-repo-digest', { id: 'morning-repo-digest', name: 'Morning Digest' }, { created_at: now - 20 * DAY })
  const notes = bot('release-notes-drafter', { id: 'release-notes-drafter', name: 'Release Notes' }, { created_at: now - 12 * DAY, harness_id: 'codex', isolated_computer: true })
  // Its folder limit was on before it did anything, and so was the planner's.
  const triage = bot('issue-triager', { id: 'issue-triager', name: 'Issue Triager' }, { created_at: now - 9 * DAY, paused: true })
  const planner = bot(null, { id: 'planner', name: 'Trip planner with a rather long name' }, { avatar: '@05:07', created_at: now - 3 * DAY, isolated_computer: true })
  const bots = [scout, reviewer, digest, notes, triage, planner]
  const groups = [{ id: 'release-crew', name: 'Release crew', bot_ids: ['pr-reviewer', 'release-notes-drafter'], note: '', created_at: now - 5 * DAY }]

  const chat = (id, title, bot_id, ago, extra = {}) => ({
    ...session(id, title, extra.harness ?? 'claude', extra.workspace ?? `/preview/bots/${bot_id}`), bot_id, ago, ...extra,
  })
  const talk = (...lines) => lines.map((text, index) => ({ role: index % 2 ? 'assistant' : 'user', text }))
  const chats = [
    chat('scout-now', 'Compare the two map libraries', 'scout', 12 * MINUTE, { lines: talk(
      'Compare the two map libraries we talked about.',
      '**MapLibre** is the better fit. It is open source, renders offline tiles, and its bundle is about 230 kB gzipped. The other one needs a key for every view.\n\nThe one thing you lose is built-in traffic data.',
    ) }),
    // It was given a project once, so it stood in that project's list.
    chat('scout-old', 'Find the date the format changed', 'scout', 6 * DAY, { workspace: '/preview/rma', lines: talk(
      'Find the date the export format changed.', 'It changed on 3 March, in the commit "Write dates as ISO 8601".',
    ) }),
    chat('review-now', 'Review pull request 48', 'pr-reviewer', 2 * HOUR, { lines: talk(
      'Review pull request 48.', 'Two things to fix before it goes in: the retry has no limit, and the new column has no index.',
    ) }),
    chat('digest-now', 'What changed this week?', 'morning-repo-digest', DAY, { lines: talk(
      'What changed this week?', 'Eleven pull requests went in. The largest one moved the sidebar to one list.',
    ) }),
    chat('digest-run', 'Morning Digest (look_around)', 'morning-repo-digest', 3 * HOUR, { started_by: 'routine', brief_mode: 'look_around', lines: [
      { role: 'user', text: 'Look around and report what changed.' },
      { role: 'assistant', text: 'Three pull requests went in overnight. Nothing needs you.' },
    ] }),
    chat('notes-handoff', 'Handoff from @pr-reviewer', 'release-notes-drafter', 26 * HOUR, { harness: 'codex', started_by: 'handoff', lines: [
      { role: 'user', text: 'Write the note for pull request 47.' }, { role: 'assistant', text: 'Drafted: "Dates in exports are now ISO 8601."' },
    ] }),
    chat('crew-now', 'Get the release ready', 'pr-reviewer', 5 * HOUR, { participant_bot_ids: ['pr-reviewer', 'release-notes-drafter'], lines: talk(
      'Get the release ready.', 'Both open pull requests are reviewed. @release-notes-drafter has what it needs for the notes.',
    ) }),
    chat('helper-old', 'Rename the build scripts', 'old-helper', 30 * DAY, { lines: talk(
      'Rename the build scripts.', 'Done. All four start with "build:" now.',
    ) }),
  ]
  const worker = { ...session('scout-worker', 'Measure both bundles', 'codex', '/preview/bots/scout'), ago: 11 * MINUTE,
    parent: { chat: 'scout-now', depth: 1, spawned_at: (now - 11 * MINUTE) / 1000 }, lines: talk('Measure both bundles.', '228 kB and 291 kB, gzipped.') }
  const plain = [
    { ...session('plain-map', 'Redraw the map when the zoom changes', 'claude', '/preview/rma'), ago: 40 * MINUTE, lines: talk('Redraw the map when the zoom changes.', 'It redraws now, at most once per frame.') },
    { ...session('plain-shell', 'Why does my shell start slowly?', 'codex', null), ago: 8 * HOUR, lines: talk('Why does my shell start slowly?', 'Your profile loads a completion script that takes 700 ms.') },
  ]
  const routines = [
    { id: 'routine-digest', kind: 'routine', bot_id: 'morning-repo-digest', name: 'Morning report', instruction: 'Tell me what changed since yesterday.', cron_5: '0 8 * * 1-5', timezone: zone, enabled: true },
    { id: 'routine-deps', kind: 'routine', bot_id: 'scout', name: 'Look for outdated packages', instruction: 'List packages with a known hole, and open a pull request for the small ones.', cron_5: '0 */4 * * *', timezone: zone, enabled: true,
      last_run_status: 'failed', last_error: 'npm registry did not answer' },
    { id: 'goal-release', kind: 'goal', bot_id: 'pr-reviewer', name: 'Get the release branch green', instruction: 'Fix what fails on the release branch.', enabled: true, status: 'active', until: 'the release is out',
      triggers: [{ id: 't1', source: 'github', event: 'check_run.failed' }] },
    { id: 'check-prs', kind: 'check_in', bot_id: 'pr-reviewer', name: 'Pull requests that wait too long', instruction: 'Tell me when one waits for more than two days.', cadence: 'every4_hours', enabled: true },
  ]
  const findings = [
    { id: 'find-1', bot_id: 'pr-reviewer', check_in_id: 'check-prs', title: 'Two pull requests have waited three days', summary: 'Redraw the map (#214) and Cache the tiles (#219) wait for a review from you.', status: 'open', created_at_ms: now - 2 * HOUR },
  ]
  return { bots, groups, routines, findings, chats: [...chats, worker, ...plain], projects: [{ id: 'rma', name: 'RMA', folders: ['/preview/rma'] }, { id: 'website', name: 'Website', folders: ['/preview/website'] }] }
}

const zone = Intl.DateTimeFormat().resolvedOptions().timeZone

/// Event routines in every state: one that works, one that waits out a limit,
/// one GitHub is signed out for, one off, and one from before events worked.
export function eventRoutines({ now }) {
  const minute = HOUR / 60
  const on = (id, name, instruction, event, watch, more = {}) => ({
    id, kind: 'routine', bot_id: 'scout', name, instruction, cron_5: '', timezone: zone, enabled: true,
    event: { only_tells: false, ...event }, watch: { checked_at_ms: now - minute, waiting: 0, left_out: 0, ...watch }, ...more,
  })
  return [
    on('event-checks', 'Find out why a check failed', 'Find out why the check failed, and open a pull request with the fix.', { kind: 'check_failed', repository: 'acme/rma' }, { started_at_ms: now - 2 * HOUR }),
    on('event-prs', 'Welcome new pull requests', 'Read the pull request and say what a reviewer should look at first.', { kind: 'pr_opened', repository: 'acme/website' },
      { started_at_ms: now - 12 * minute, waiting: 3, held: { text: 'It started 6 times within an hour, so the next run waits.', at_ms: now, until_ms: now + 20 * minute } }),
    on('event-issue', 'Plan my new issues', 'Write a short plan for the issue.', { kind: 'issue_assigned', only_tells: true }, { problem: 'GitHub is signed out on this computer. Run gh auth login in a terminal.' }),
    on('event-chat', 'Tidy up after a chat', 'Write the changelog line for what the chat did.', { kind: 'chat_finished' }, { checked_at_ms: null }),
    on('event-backup', 'Check the backup', 'Look at the backup log and tell me what went wrong.', { kind: 'address_called' }, { started_at_ms: now - 26 * HOUR }, { enabled: false }),
    { id: 'goal-old', kind: 'goal', bot_id: 'scout', name: 'Keep the build green', instruction: 'Find out why the build broke.', enabled: false, status: 'paused', until: null, event: { kind: 'check_failed', only_tells: false },
      note: 'Open it and pick what starts it.', triggers: [{ id: 't1', source: 'github', event: 'check_run.failed' }] },
  ]
}

const freshRoundUp = () => ({
  enabled: false, cadence: 'every4_hours', coverage: {},
  instructions: 'Raise only urgent blockers, security alerts, failed releases, or decisions waiting on the user. Hold back routine chatter and duplicate updates.',
  closed_items: [
    { id: 'c1', bot_id: 'pr-reviewer', title: 'A release check failed twice', reason: 'It blocks today\'s release.', disposition: 'raised', recorded_at_ms: Date.now() - 5 * HOUR },
    { id: 'c2', bot_id: 'scout', title: 'A minor version of vite is out', reason: 'Nothing depends on it yet.', disposition: 'held_back', recorded_at_ms: Date.now() - 26 * HOUR },
  ],
})

/// A small part of what the daemon reads from a sentence.
function readSentence({ sentence = '', bot_id = null, timezone = zone }) {
  const said = sentence.toLowerCase()
  const draft = { bot_id, name: sentence.slice(0, 56), what: sentence, does: 'act', starts: 'schedule', cron_5: null, timezone, done_when: null, how_often: null }
  if (/every [1-9] minutes/.test(said)) return { status: 'refused', detail: 'Routines cannot run every 5 minute(s); minimum cadence is every 15 minutes.', fix: null }
  if (/tomorrow at/.test(said)) return { status: 'refused', detail: 'One-shot future timestamps cannot be expressed as a repeating 5-field routine.', fix: null }
  if (/^when |whenever /.test(said)) {
    const event = [[/check|build/, 'check_failed'], [/pull request/, 'pr_opened'], [/assigned/, 'issue_assigned'], [/issue/, 'issue_opened'], [/chat/, 'chat_finished'], [/web address/, 'address_called']]
      .find(([names]) => names.test(said))?.[1]
    const read = { ...draft, does: /let me know|only tell/.test(said) ? 'only_tell' : 'act', starts: 'event', event }
    return event ? { status: 'ready', draft: read } : { status: 'needs_more', missing: 'event', draft: read }
  }
  if (/linear/.test(said)) return { status: 'refused', detail: 'This Bot does not currently have access to linear.', fix: 'connect_app' }
  if (/let me know|only tell|notify me/.test(said)) {
    const how_often = /every 4 hours/.test(said) ? 'every4_hours' : /every hour/.test(said) ? 'every_hour' : /every day|daily/.test(said) ? 'once_daily' : null
    return how_often ? { status: 'ready', draft: { ...draft, does: 'only_tell', how_often } } : { status: 'needs_more', missing: 'time', draft: { ...draft, does: 'only_tell' } }
  }
  const at = said.match(/at (\d{1,2})(?::(\d\d))?\s*(am|pm)?/)
  const hour = at ? (Number(at[1]) % 12) + (at[3] === 'pm' ? 12 : 0) : 9
  const days = /weekday/.test(said) ? '1-5' : /monday/.test(said) ? '1' : /every (day|morning)|daily/.test(said) ? '*' : null
  if (days) return { status: 'ready', draft: { ...draft, cron_5: `${Number(at?.[2] ?? 0)} ${hour} * * ${days}` } }
  return /every /.test(said) ? { status: 'needs_more', missing: 'time', draft } : { status: 'not_routine', detail: "Couldn't read that as a routine." }
}

/**
 * The bot routes. `handle` gives `{ body, status }`, or null for a route that
 * is not one of these. `startRun(bot, title)` makes the chat of a routine.
 */
export function createMockBots({ startRun }) {
  let bots = []
  let groups = []
  let routines = []
  let findings = []
  let roundUp = null
  let boundaries = []
  let secrets = new Set()
  let audit = []
  let ghNeeds = null
  let repositories = []
  const ok = (body = { ok: true }, status = 200) => ({ body, status })
  const missing = () => ok({ error: 'No such bot' }, 404)

  function reset(next = {}) {
    bots = next.bots ?? []
    groups = next.groups ?? []
    routines = structuredClone(next.routines ?? [])
    findings = structuredClone(next.findings ?? [])
    roundUp = freshRoundUp()
    boundaries = []
    secrets = new Set(['openremote/bots/pr-reviewer/github-app_credential'])
    audit = []
    ghNeeds = next.ghNeeds ?? null
    repositories = next.repositories ?? ['acme/rma', 'acme/website']
  }

  const remember = (bot) => {
    const snapshot = keepVersion(bot.memory_md)
    bot.memory_history = [snapshot, ...(bot.memory_history ?? [])]
    return snapshot
  }

  function handle(method, path, body = {}) {
    if (path === '/routines' && method === 'GET') {
      return ok({ routines: routines.filter((row) => row.kind === 'routine'), rows: routines.map(({ id, kind, bot_id, name, instruction, enabled, until = null, last_error = null, event, note, watch, ...row }) => ({
        id, kind, bot_id, name, what: instruction, enabled, until, last_error, event, note, watch,
        starts: event ? 'when something happens' : kind === 'routine' ? `${row.cron_5} (${row.timezone})` : kind === 'goal' ? `${row.triggers.length} trigger(s)` : row.cadence,
        does: kind === 'check_in' || event?.only_tells ? 'Only tell you' : 'Act for you',
        band: !enabled ? 'off_or_done' : last_error ? 'warning' : kind === 'goal' || event ? 'event_or_manual' : 'scheduled_on',
        next_fire_at_ms: enabled && kind !== 'goal' && !event ? Date.now() + HOUR : null,
      })) })
    }
    if (path === '/goals' && method === 'GET') return ok({ goals: routines.filter((row) => row.kind === 'goal') })
    if (path === '/check-ins' && method === 'GET') return ok({ check_ins: routines.filter((row) => row.kind === 'check_in') })
    if (path === '/routines/read') return ok(readSentence(body))
    if (path === '/event-routines' && method === 'GET') {
      const kinds = ['check_failed', 'pr_opened', 'issue_opened', 'issue_assigned', 'chat_finished', 'address_called']
      return ok({ repositories, events: kinds.map((kind, at) => ({ kind, ready: at > 3 || !ghNeeds, needs: at > 3 ? null : ghNeeds })) })
    }
    if (path === '/event-routines' && method === 'POST') {
      const { replaces, ...rest } = body
      routines = routines.filter((row) => row.id !== replaces)
      const row = { id: randomUUID(), kind: 'routine', enabled: true, cron_5: '', timezone: zone, watch: { waiting: 0, left_out: 0 }, ...rest }
      routines.push(row)
      return ok({ routine: row }, 201)
    }
    const address = path.match(/^\/event-routines\/([^/]+)\/address$/)
    if (address) return ok({ url: `http://127.0.0.1:51234/routines/${address[1]}?key=${(method === 'POST' ? randomUUID() : 'preview-key-not-real').replaceAll('-', '')}` })
    if (/^\/(routines|goals|check-ins)$/.test(path) && method === 'POST') {
      const kind = path === '/goals' ? 'goal' : path === '/check-ins' ? 'check_in' : 'routine'
      const row = { id: randomUUID(), kind, enabled: true, ...body, name: body.name ?? body.title ?? body.subject }
      if (kind === 'goal') Object.assign(row, { status: 'active', triggers: [], until: body.success_criteria ?? null })
      routines.push(row)
      return ok({ [kind]: row }, 201)
    }
    const one = path.match(/^\/(?:routines|goals)\/([^/]+)(\/(?:triggers|complete|pause|resume))?$/)
    const target = one && routines.find((each) => each.id === one[1])
    if (one && !target && (!one[2] || path.startsWith('/goals'))) return ok({ error: `routine '${one[1]}' not found` }, 404)
    if (one && method === 'DELETE') {
      routines = routines.filter((each) => each !== target)
      return ok({ deleted: true, id: one[1] })
    }
    if (one && method === 'PATCH') {
      const { trigger, success_criteria, ...rest } = body
      Object.assign(target, rest, trigger && { triggers: [{ id: randomUUID(), ...trigger }] }, success_criteria !== undefined && { until: success_criteria })
      if (rest.enabled) target.last_error = null
      if (rest.event) Object.assign(target, { cron_5: '', note: undefined, watch: { waiting: 0, left_out: 0 } })
      if (rest.cron_5) Object.assign(target, { event: undefined, watch: undefined })
      return ok({ row: target })
    }
    if (one?.[2] === '/triggers') {
      target.triggers.push({ id: randomUUID(), ...body })
      return ok({ goal: target }, 201)
    }
    if (one?.[2] && path.startsWith('/goals')) {
      target.enabled = one[2] === '/resume'
      target.status = { '/complete': 'completed', '/pause': 'paused', '/resume': 'active' }[one[2]]
      return ok({ goal: target })
    }
    if (path === '/check-in-items') return ok({ items: findings })
    const found = path.match(/^\/check-in-items\/([^/]+)\/(feedback|dismiss)$/)
    if (found) {
      const item = findings.find((each) => each.id === found[1])
      if (!item) return ok({ error: 'No such finding' }, 404)
      Object.assign(item, found[2] === 'dismiss' ? { status: 'dismissed' } : { feedback: body.feedback })
      return ok({ item })
    }
    if (path.startsWith('/chief-of-staff')) {
      if (path.endsWith('/set-up')) Object.assign(roundUp, { cadence: body.cadence, coverage: body.coverage, enabled: body.enabled !== false })
      else if (path.endsWith('/reset')) roundUp.instructions = freshRoundUp().instructions
      else if (path.endsWith('/instructions')) roundUp.instructions = body.instructions
      const swept = path.endsWith('/sweep') ? { swept_bot_ids: bots.map((bot) => bot.config.id).filter((id) => (roundUp.coverage[id] ?? 'report_to_chief') === 'report_to_chief') } : {}
      return ok({ chief_of_staff: roundUp, ...swept })
    }
    const routine = path.match(/^\/routines\/([^/]+)\/(pause|resume|run)$/)
    if (routine && method === 'POST') {
      const row = routines.find((each) => each.id === routine[1])
      if (!row) return ok({ error: 'No such routine' }, 404)
      if (routine[2] === 'run') return ok({ session_id: startRun(row.bot_id, row.name).id })
      row.enabled = routine[2] === 'resume'
      return ok(row)
    }
    if (path === '/boundaries') {
      if (method === 'PUT') boundaries = body.rules ?? []
      return ok({ rules: boundaries })
    }
    if (path === '/boundaries/translate') {
      const text = String(body.text ?? '')
      const rule = {
        id: `bnd-${randomUUID().slice(0, 8)}`, name: text, effect: /^(allow|permit)\b/i.test(text) ? 'permit' : 'forbid',
        action: /shell|command/i.test(text) ? 'run_command' : /visit|browse/i.test(text) ? 'navigate' : '*', bot_id: null,
        initiator_not_person: /routine|background/i.test(text) || null, dry_run: false, enabled: true,
      }
      rule.cedar_text = `${rule.effect} (principal, action == Action::"${rule.action}", resource)${rule.initiator_not_person ? '\nwhen { context.initiator != "person" }' : ''};`
      return ok({ rule })
    }
    if (path === '/what-if/check') {
      const said = `${body.command_or_target} ${body.tool_name}`
      const guard = bots.find(({ config }) => config.id === body.bot_id)?.guard_rules ?? []
      const denied = guard.find((rule) => rule.kind === 'deny' && said.includes(rule.pattern.replaceAll('*', '')))
      const risky = /--force|rm -rf|sudo/.test(said)
      const verdict = denied ? { verdict: 'deny', reason: `Denied by explicit rule '${denied.id}'` }
        : risky ? { verdict: 'ask', reason: 'High-risk guard requires approval: destructive git force push' } : { verdict: 'allow', reason: 'Permitted by policy' }
      audit.push(verdict.verdict)
      return ok({ result: { final_verdict: verdict, once_only: risky, layers: [
        { layer: 'boundaries', outcome: 'pass', detail: 'No forbidding boundary matched' },
        { layer: 'safety_guard', outcome: denied ? 'deny' : risky ? 'always_ask' : 'ask', detail: verdict.reason },
      ] } })
    }
    if (path.startsWith('/audit-events/export')) return ok({ csv: ['timestamp,outcome', ...audit.map((outcome) => `${Date.now()},${outcome}`)].join('\n') })
    if (path === '/bots' && method === 'GET') return ok({ bots, groups })
    if (path === '/bots' && method === 'POST') {
      if (bots.some((bot) => bot.config.id === body.id)) return ok({ error: 'A bot with this id exists.' }, 409)
      const { soul_md = '', memory_md = '', connectors, acl, ...config } = body
      const bot = createBotFromTemplate(null, { id: config.id, name: config.name, harnessId: config.harness_id })
      Object.assign(bot.config, config, { created_at: Date.now() })
      Object.assign(bot, { soul_md, memory_md, memory_history: [], suggestions: [], automations: [], threads: [], questions: [] })
      if (connectors) bot.connectors = connectors
      if (acl) bot.acl = acl
      bots.push(bot)
      return ok({ config: bot.config }, 201)
    }
    // Which bot a message in New chat names, as the daemon answers it.
    if (path === '/sessions/route' && method === 'POST') {
      const named = body.prompt?.match(/(?:^|\s)@([a-z0-9][a-z0-9_-]*)/i)?.[1]?.toLowerCase()
      const bot = bots.find(({ config }) => config.id === named || config.handle === named)
      return ok({ bot_id: bot?.config.id ?? null, participant_bot_ids: [] })
    }
    if (path === '/bots/groups' && method === 'POST') {
      groups = [...groups.filter((group) => group.id !== body.id), body]
      return ok({ group: body })
    }
    const group = path.match(/^\/bots\/groups\/([^/]+)$/)?.[1]
    if (group && method === 'DELETE') {
      groups = groups.filter((each) => each.id !== decodeURIComponent(group))
      return ok()
    }
    if (path === '/bots/secrets') {
      if (method === 'POST') secrets.add(body.key_ref)
      return ok({ refs: [...secrets] })
    }
    if (path === '/bots/secrets/delete') return ok({ deleted: secrets.delete(body.key_ref) })
    if (path === '/bots/test-connection') return ok(/example/.test(body.endpoint ?? '') ? { ok: true, latency_ms: 84 } : { ok: false, error: 'Nothing answered at this address.' })
    const [, id, rest = ''] = path.match(/^\/bots\/([^/]+)(?:\/(.+))?$/) ?? []
    if (!id) return null
    const bot = bots.find((each) => each.config.id === decodeURIComponent(id))
    if (!bot) return missing()
    if (!rest && method === 'GET') return ok(bot)
    if (!rest && method === 'PUT') {
      Object.assign(bot.config, body)
      return ok({ config: bot.config })
    }
    if (!rest && method === 'DELETE') {
      bots = bots.filter((each) => each !== bot)
      return ok()
    }
    if (rest === 'soul' && method === 'PUT') bot.soul_md = body.content
    else if (rest === 'memory' && method === 'PUT') {
      if (bot.memory_md !== body.content) remember(bot)
      bot.memory_md = body.content
    } else if (rest === 'memory/undo' && method === 'POST') {
      const version = body.snapshot_id ? bot.memory_history.find((each) => each.id === body.snapshot_id) : bot.memory_history[0]
      if (!version) return ok({ error: 'Nothing to undo' }, 409)
      if (body.snapshot_id) remember(bot)
      else bot.memory_history = bot.memory_history.slice(1)
      bot.memory_md = versionText.get(version.id) ?? ''
      return ok({ content: bot.memory_md, restored_snapshot: version })
    } else if (rest === 'reset' && method === 'POST') {
      const snapshot = remember(bot)
      bot.memory_md = ''
      return ok({ snapshot })
    } else if (rest === 'preferences' && method === 'POST') {
      bot.preferences = { ...bot.preferences, ...body }
      return ok({ preferences: bot.preferences })
    } else if (rest === 'duplicate' && method === 'POST') {
      const copy = structuredClone(bot)
      Object.assign(copy.config, { id: body.id, name: body.name, handle: body.handle, created_at: Date.now() })
      Object.assign(copy, { memory_md: '', memory_history: [], threads: [], questions: [] })
      bots.push(copy)
      return ok(copy, 201)
    } else if (rest === 'connectors' || rest === 'acl') bot[rest] = body
    else if (rest === 'automations') bot.automations = body.automations ?? []
    else if (rest === 'guard') bot.guard_rules = body.rules ?? []
    else if (rest === 'delegation') bot.config.delegation_bot_ids = body.bot_ids ?? []
    else if (/^questions\/[^/]+\/(respond|dismiss)$/.test(rest)) {
      const [, question] = rest.split('/')
      bot.questions = (bot.questions ?? []).filter((each) => each.id !== decodeURIComponent(question))
    } else return ok({ error: `Mock route not implemented: ${method} ${path}` }, 501)
    return ok()
  }

  return { handle, reset }
}
