// Chats from other Apps for the preview: one of each state an outside chat can
// be in. The pages have the shape the daemon sends (native_chats/continued.rs).

import { randomUUID } from 'node:crypto'

const PAGE = 60
const IDS = { idle: 'a', busy: 'b', archived: 'c', conflict: 'd', long: 'e', tools: 'f', unknown: '0' }
const PIXEL = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAFklEQVR4nGP8z8DAwMDAxMDAwMDAAAANHQEDasKb6QAAAABJRU5ErkJggg==', 'base64')

const user = (text, images = []) => ({ type: 'message.added', message: { id: randomUUID(), role: 'user', text, images } })
const agent = (text) => ({ type: 'message.added', message: { id: randomUUID(), role: 'assistant', text } })
const note = (text) => ({ type: 'note.added', text })
const end = (coarse = 'completed') => ({ type: 'turn.completed', turn: 0, outcome: coarse, coarse })
const step = (name, input, output, failed = false) => {
  const call_id = randomUUID()
  return [
    { type: 'tool.started', turn: 0, name, input, call_id },
    { type: 'tool.result', turn: 0, name, output, is_error: failed, call_id },
  ]
}
const run = (command, output, failed) => step('commandExecution', { command }, output, failed)
const edit = (path, diff) => {
  const changes = { changes: [{ path, kind: { type: 'update' }, diff }] }
  return step('fileChange', changes, JSON.stringify(changes))
}

const HISTORIES = {
  idle: () => [
    user('The chart legend overlaps the axis on narrow screens. Can you look?', [{ blob: 'native-0-0', mime: 'image/png' }]),
    agent('I will find where the legend is placed, then move it below the chart when there is no room.'),
    ...run('rg -n "legend" src/chart', 'src/chart/Legend.jsx:12: position: absolute\nsrc/chart/Chart.jsx:48: <Legend />'),
    ...edit('src/chart/Legend.jsx', '@@ -10,3 +10,4 @@\n .legend {\n-  position: absolute;\n+  position: static;\n+  margin-top: 8px;\n }\n'),
    agent('The legend now sits below the chart on narrow screens.'), end(),
    note('This session was compacted before this message.'),
    user('Add a test for it.'),
    ...run('npm test -- legend', '1 test failed: expected 8, got 0', true),
    ...edit('src/chart/Legend.test.jsx', '@@ -0,0 +1,2 @@\n+test("legend is static", () => {\n+})\n'),
    ...run('npm test -- legend', '1 test passed'),
    agent('The test covers the narrow layout, and it passes.'), end(),
  ],
  busy: () => [user('Split the release script into steps.'), agent('Reading the script first.'), ...run('cat scripts/release.sh', '#!/bin/sh\nnpm run build')],
  archived: () => [user('Which port does the preview use?'), agent('Port 5176.'), end()],
  unknown: () => [user('Rename the settings file.'), ...run('git mv settings.js prefs.js', '')],
  long: () => Array.from({ length: 220 }, (_, i) => [
    user(`Question ${i + 1}: what does part ${i + 1} of the importer do?`),
    agent(`Part ${i + 1} reads one row, checks its date and writes it to the store. `.repeat(3)), end(),
  ]).flat(),
  tools: () => [
    user('Update every icon import to the new package.'),
    ...Array.from({ length: 45 }, (_, i) => i % 3 === 2
      ? edit(`src/icons/Icon${i}.jsx`, `@@ -1 +1 @@\n-import { Icon${i} } from 'old-icons'\n+import { Icon${i} } from 'new-icons'\n`)
      : run(i % 3 ? `npx eslint src/icons/Icon${i}.jsx` : `sed -n 1,5p src/icons/Icon${i}.jsx`, 'ok')).flat(),
    agent('All 15 files now import from the new package.'), end(),
  ],
}

export function createMockOutside({ session, add, addEvent }) {
  const hour = 3_600_000
  const streams = new Set()
  let now, rows, histories, taken, elsewhere, timer
  let revision = 0
  const tell = () => {
    revision += 1
    for (const res of streams) res.write(`data: {"epoch":"preview","rev":${revision}}\n\n`)
  }
  const kinds = new Map(Object.entries(IDS).map(([kind, letter]) => [letter.repeat(32), kind]))
  const makeRows = () => [
    ['idle', 'codex', 'Fix the overlapping chart legend', 1, {}],
    ['busy', 'claude', 'Split the release script', 0, { running: true }],
    ['tools', 'codex', 'Move the icons to the new package', 3, {}],
    ['long', 'claude', 'How the importer works', 5, {}],
    ['unknown', 'codex', 'Rename the settings file', 6, { running: true }],
    ['conflict', 'claude', 'Two copies of one chat', 8, { conflict: true }],
    ['archived', 'codex', 'Which port the preview uses', 30, { archived: true }],
  ].map(([kind, app, title, ago, more]) => ({
    id: IDS[kind].repeat(32), source_id: 'preview', app, title, cwd: '/preview/rma', updated_at: now - ago * hour, created_at: now - (ago + 2) * hour,
    archived: false, conflict: false, generation: kind, running: false, ...more,
  }))
  // The busy chat goes on being written in its own App.
  function workOn() {
    const busy = histories.busy
    if (!elsewhere || busy.length > 60) return
    for (const event of run(`npm run step-${busy.length}`, 'done')) busy.push({ ...event, seq: busy.length + 1, at: Date.now() })
    tell()
  }
  function reset(active) {
    clearInterval(timer)
    rows = []
    taken = new Map()
    if (!active) return
    now = Date.now()
    rows = makeRows()
    histories = Object.fromEntries(Object.entries(HISTORIES).map(([kind, make]) =>
      [kind, make().map((event, i, all) => ({ ...event, ...(event.message && { message: { ...event.message, id: `native-${i}-0` } }), seq: i + 1, at: now - (all.length - i) * 60_000 }))]))
    elsewhere = true
    timer = setInterval(workOn, 4_000)
    timer.unref()
    tell()
  }

  const state = (kind) => ({
    open: kind === 'busy' && elsewhere ? 'elsewhere' : kind === 'unknown' ? 'unknown' : 'no',
    ...(kind === 'busy' && elsewhere ? { place: 'VS Code' } : {}),
    busy: kind === 'busy' && elsewhere, archived: kind === 'archived', conflict: kind === 'conflict', folder: true,
  })

  return {
    reset,
    /** Whether the busy chat is still open in its own App. */
    set: (open) => { elsewhere = open; tell() },
    /** The chats Search looks in, and those it cannot. */
    searched: () => ({
      chats: rows.filter((row) => !row.conflict && !taken.has(row.id)).map((row) => ({
        id: row.id, title: row.title, updated_at: row.updated_at, events: histories[kinds.get(row.id)],
        about: { chat_id: row.id, app: row.app, archived: row.archived },
      })),
      leftOut: rows.filter((row) => row.conflict).length,
    }),
    /** `{ body, status }`, `{ picture }`, `{ streaming }`, or null for a path that is not one of these. */
    handle(method, path, query, body, res) {
      if (/^\/(sessions\/[^/]+\/)?blobs\/native-/.test(path)) return { picture: PIXEL }
      if (path === '/native-chats') {
        const all = rows.map((row) => (taken.has(row.id) ? { ...row, managed: true } : row))
        return { body: { epoch: 'preview', revision, sources: [], total: all.length, next: null, rows: all } }
      }
      if (path === '/native-chats/stream') {
        res.writeHead(200, { 'content-type': 'text/event-stream', 'cache-control': 'no-cache' })
        res.write(`data: {"epoch":"preview","rev":${revision}}\n\n`)
        streams.add(res)
        res.on('close', () => streams.delete(res))
        return { streaming: true }
      }
      const [, id, part] = path.match(/^\/native-chats\/([a-f0-9]{32})\/(history|state|settings|continue|pictures\/\d+\/\d+)$/) ?? []
      const kind = kinds.get(id)
      if (!kind) return null
      if (part.startsWith('pictures/')) return { picture: PIXEL }
      if (part === 'state') return { body: state(kind) }
      if (part === 'settings') return { body: { permission_mode: 'accept_edits' } }
      const refuse = (error) => ({ status: 409, body: { error } })
      if (part === 'history') {
        if (kind === 'conflict') return refuse('This App history changed. Reload the latest view.')
        const events = histories[kind]
        const after = Number(query.get('after') ?? NaN)
        const before = Number(query.get('before') ?? NaN)
        const to = Number.isNaN(before) ? events.length : before
        const sought = Number(query.get('from') ?? NaN)
        const from = !Number.isNaN(sought) ? Math.max(0, sought - PAGE) : Number.isNaN(after) ? Math.max(0, to - PAGE) : after
        return { body: {
          items: [], events: events.slice(from, to), before: from && Number.isNaN(after) ? String(from) : null,
          next: String(events.length), more: false, gaps: 0,
        } }
      }
      if (method !== 'POST') return null
      const picked = Object.fromEntries((body.picked ?? []).map((field) => [field, body[field] ?? null]))
      if (!body.copy && taken.has(id)) return { body: Object.assign(taken.get(id), picked) }
      if (!body.copy && state(kind).open === 'elsewhere') return refuse('This chat is open in VS Code. Close it there, then send again.')
      const row = rows.find((one) => one.id === id)
      const chat = session(randomUUID(), row.title, row.app, row.cwd)
      Object.assign(chat, { status: 'stopped', model: body.model ?? null, permission_mode: 'accept_edits', harness_session_ref: id }, picked)
      let turn = 0
      for (const event of histories[kind]) {
        const { seq: _seq, ...rest } = event
        addEvent(chat, 'turn' in rest ? { ...rest, turn } : rest)
        if (event.type === 'turn.completed') turn += 1
      }
      add(chat)
      if (!body.copy) taken.set(id, chat)
      tell()
      return { body: chat }
    },
  }
}
