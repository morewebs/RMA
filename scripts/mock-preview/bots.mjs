import { randomUUID } from 'node:crypto'
import { createBotFromTemplate } from '../../src/bots.js'

// Bots for the preview: the routes Bots calls, over bots kept in memory, and
// the chats of the `bots` scenario. The chats themselves stay in backend.mjs.

const MINUTE = 60_000
const HOUR = 60 * MINUTE
const DAY = 24 * HOUR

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
  scout.memory_history = [{ id: 'mem-1', created_at: now - 2 * DAY, content: 'Prefers short answers with a link.\n' }]
  const reviewer = bot('pr-reviewer', { id: 'pr-reviewer', name: 'PR Reviewer' }, { created_at: now - 30 * DAY })
  reviewer.connectors = { connectors: [{ kind: 'github', enabled: true, config: {} }] }
  reviewer.questions = [{
    id: 'question-1', question: 'Should I also review drafts?', suggested_replies: ['Yes, all of them', 'Only when I ask'],
    status: 'open', created_at: now - 50 * MINUTE,
  }]
  const digest = bot('morning-repo-digest', { id: 'morning-repo-digest', name: 'Morning Digest' }, { created_at: now - 20 * DAY })
  const notes = bot('release-notes-drafter', { id: 'release-notes-drafter', name: 'Release Notes' }, { created_at: now - 12 * DAY, harness_id: 'codex' })
  const triage = bot('issue-triager', { id: 'issue-triager', name: 'Issue Triager' }, { created_at: now - 9 * DAY, paused: true })
  const planner = bot(null, { id: 'planner', name: 'Trip planner with a rather long name' }, { avatar: '@05:07', created_at: now - 3 * DAY })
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
    { id: 'routine-digest', kind: 'routine', bot_id: 'morning-repo-digest', name: 'Morning report', instruction: 'Tell me what changed since yesterday.', cron_5: '0 8 * * 1-5', starts: 'Weekdays at 8:00', enabled: true },
  ]
  return { bots, groups, routines, chats: [...chats, worker, ...plain], projects: [{ id: 'rma', name: 'RMA', folders: ['/preview/rma'] }, { id: 'website', name: 'Website', folders: ['/preview/website'] }] }
}

/**
 * The bot routes. `handle` gives `{ body, status }`, or null for a route that
 * is not one of these. `startRun(bot, title)` makes the chat of a routine.
 */
export function createMockBots({ startRun }) {
  let bots = []
  let groups = []
  let routines = []
  let boundaries = []
  const ok = (body = { ok: true }, status = 200) => ({ body, status })
  const missing = () => ok({ error: 'No such bot' }, 404)

  function reset(next = {}) {
    bots = next.bots ?? []
    groups = next.groups ?? []
    routines = next.routines ?? []
    boundaries = []
  }

  const remember = (bot) => {
    const snapshot = { id: `mem-${randomUUID().slice(0, 8)}`, created_at: Date.now(), content: bot.memory_md }
    bot.memory_history = [snapshot, ...(bot.memory_history ?? [])]
    return snapshot
  }

  function handle(method, path, body = {}) {
    if (path === '/routines' && method === 'GET') return ok({ rows: routines })
    if (path === '/routines' && method === 'POST') {
      const row = { id: randomUUID(), kind: 'routine', enabled: true, ...body }
      routines.push(row)
      return ok(row, 201)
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
    if (path === '/bots/secrets') return ok({ refs: [] })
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
      const [last, ...older] = bot.memory_history
      if (!last) return ok({ error: 'Nothing to undo' }, 409)
      Object.assign(bot, { memory_md: last.content, memory_history: older })
      return ok({ content: last.content, restored_snapshot: { id: last.id }, memory_history: older })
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
