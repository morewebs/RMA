// The rules of the web device view: what the synced-chat summary may say, how
// the poll cursor moves, what a refused chat means, and the shape of a prompt
// request. Pure, because a browser view that only works when a machine is
// awake is a view nobody can test.

import assert from 'node:assert/strict'
import test from 'node:test'
import {
  EMPTY_SUMMARY,
  STALE_READS_PER_POLL,
  STALE_REREAD_MS,
  advanceCursor,
  answerLabel,
  foldPage,
  answerRefusal,
  answerRequest,
  canAnswerDecision,
  canSend,
  chatRefusal,
  createPairedRange,
  createSummarySources,
  decisionOptions,
  groupByDay,
  hydrateTitles,
  pageSize,
  promptRequest,
  relativeWhen,
  rowLine,
  rowTitle,
  mergeSyncedSummaries,
  refreshedSession,
  lastPrompt,
  shortId,
  staleSummaryRows,
  summaryList,
  syncedSession,
  summaryRow,
} from './sync-view.js'

const page = (...seqs) => ({ events: seqs.map((seq) => ({ seq, type: 'message.added' })), head: Math.max(0, ...seqs) })

test('the summary lists the synced chats newest first and never lists a tombstoned one', () => {
  const rows = summaryList(
    {
      v: 1,
      sessions: [
        { id: 'old', executor: 'build-box', head: 10, updated_at: 1000 },
        { id: 'deleted', executor: 'build-box', head: 4, updated_at: 9000 },
        { id: 'new', executor: 'studio-mini', head: 2, updated_at: 5000 },
        null,
        7,
        { id: '' },
      ],
      tombstones: [{ id: 'deleted', at: 9000, by: 'build-box' }, {}, null],
    },
    {},
  )
  assert.deepEqual(rows.map((row) => row.id), ['new', 'old'])
  assert.equal(rows[0].executor, 'studio-mini')
  assert.equal(rows[0].head, 2)
})

test('a summary row carries only what the summary route sends', () => {
  const row = summaryRow({ id: 'a1', executor: 'build-box', head: 3, updated_at: 7 })
  assert.deepEqual(Object.keys(row).sort(), ['executor', 'head', 'id', 'title', 'updatedAt'].sort())
  // A title is never invented from a field the route does not send; it comes
  // from the log once the chat is opened.
  assert.equal(row.title, null)
  assert.equal(summaryRow({ id: 'a1', executor: 'build-box', head: 3, updated_at: 7 }, { a1: 'Named in the log' }).title, 'Named in the log')
  // The executor is a device id, and this page is already showing that
  // machine, so the row names the place rather than repeating the id.
  assert.equal(rowLine({ id: 'a1', executor: 'build-box', updatedAt: 0 }), '')
  // A titled row carries only its time; an untitled one keeps the short id
  // so two unreadable rows are still distinguishable.
  assert.equal(rowLine({ id: 'a1', updatedAt: 0 }, { when: () => '2:32 PM' }), '2:32 PM')
  assert.equal(
    rowLine({ id: 'a1', updatedAt: 0 }, { id: 'a1', when: () => '2:32 PM' }),
    'a1 · last changed 2:32 PM',
  )
})

test('the empty list says what it is and how a chat gets synced', () => {
  assert.match(EMPTY_SUMMARY, /No chats are synced from this computer yet/)
  assert.match(EMPTY_SUMMARY, /desktop app/)
  assert.match(EMPTY_SUMMARY, /Sync/)
})

test('the cursor follows the events actually read, never the head', () => {
  assert.equal(advanceCursor(0, page(1, 2, 3)), 3)
  // The same page again moves nothing: a repeated request cannot advance past
  // what was folded.
  assert.equal(advanceCursor(3, page(1, 2, 3)), 3)
  // A gap still advances the cursor past it, or the next poll asks for the same
  // gap for ever.
  assert.equal(advanceCursor(3, { events: [{ seq: 7 }, { seq: 8 }], head: 8 }), 8)
  // A head beyond the page is more to fetch, not a position to jump to: the
  // range route stops at a byte budget.
  assert.equal(advanceCursor(8, { events: [{ seq: 9 }], head: 40 }), 9)
  assert.equal(advanceCursor(9, { events: [], head: 40 }), 9)
  assert.equal(advanceCursor(0, { events: [{ seq: 'x' }, null], head: 2 }), 0)
})

test('a page counts what it carried so an empty answer is not a catch-up', () => {
  assert.equal(pageSize(page(1)), 1)
  assert.equal(pageSize({ events: [] }), 0)
  assert.equal(pageSize(null), 0)
})

test('410 is deletion and stops the poll; 404 is private or gone and also stops', () => {
  const deleted = chatRefusal({ status: 410 })
  assert.match(deleted.sentence, /deleted/)
  assert.equal(deleted.stop, true)
  const missing = chatRefusal({ status: 404 })
  assert.equal(missing.stop, true)
  const failed = chatRefusal(new Error('offline'))
  assert.equal(failed.stop, false)
  assert.match(failed.sentence, /keeps trying/)
})

test('a prompt is a POST carrying a request_id and the text', () => {
  const request = promptRequest({ id: 'abc', text: 'hello', requestId: 'req-1' })
  assert.equal(request.method, 'POST')
  assert.equal(request.path, '/sessions/abc/prompts')
  assert.deepEqual(request.body, { request_id: 'req-1', text: 'hello' })
  assert.equal(canSend('hi'), true)
  assert.equal(canSend('   '), false)
  assert.equal(canSend(null), false)
})

test('the answer body is the desktop console sent: request_id and choice, no others', () => {
  const request = answerRequest({ decisionId: 'd1', choice: 'allow', requestId: 'req-9' })
  assert.equal(request.method, 'POST')
  assert.equal(request.path, '/decisions/d1/answer')
  assert.deepEqual(Object.keys(request.body).sort(), ['choice', 'request_id'])
  assert.deepEqual(request.body, { request_id: 'req-9', choice: 'allow' })
})

test('a decision cannot be answered twice, and an answered row names the option label', () => {
  assert.equal(canAnswerDecision({ pending: true, choice: 'allow' }), true)
  assert.equal(canAnswerDecision({ pending: true, answering: true, choice: 'allow' }), false, 'one request at a time')
  assert.equal(canAnswerDecision({ pending: true, answeredChoice: 'allow', choice: 'allow' }), false, 'already answered')
  assert.equal(canAnswerDecision({ pending: false, choice: 'allow' }), false, 'a settled decision is not answerable')
  assert.equal(canAnswerDecision({ pending: true }), false, 'no choice to send')
  const item = { pending: false, answeredChoice: 'allow', options: [{ id: 'allow', label: 'Allow this command' }, { id: 'deny', label: 'Deny' }] }
  assert.equal(answerLabel(item), 'Allow this command', 'the label, never the wire id')
  assert.deepEqual(decisionOptions({ options: [{ id: 'allow', label: 'Allow' }, null, { label: 'no id' }] }).map((o) => o.id), ['allow'])
})

test('a refusal shows the daemon sentence and leaves the row answerable', () => {
  assert.equal(answerRefusal({ message: 'no such decision' }), 'no such decision')
  assert.equal(answerRefusal(new Error('')), 'The computer refused the answer.')
  // The row was sending, the request came back refused: the answering flag is
  // cleared and the same row can be answered again.
  assert.equal(canAnswerDecision({ pending: true, answering: false, choice: 'deny' }), true)
})

// ---- the list as a product surface, not a sync inspector ----

const now = new Date(2026, 10, 9, 12, 0, 0).getTime()
const day = (offset) => {
  const date = new Date(now)
  date.setDate(date.getDate() + offset)
  return date.getTime()
}

test('the list groups chats by the day they last changed', () => {
  const rows = [
    { id: 'today', updatedAt: day(0) },
    { id: 'yesterday', updatedAt: day(-1) },
    { id: 'week', updatedAt: day(-3) },
    { id: 'old', updatedAt: day(-30) },
  ]
  assert.deepEqual(
    groupByDay(rows, now).map((group) => [group.label, group.rows.map((row) => row.id)]),
    [
      ['Today', ['today']],
      ['Yesterday', ['yesterday']],
      ['Previous 7 days', ['week']],
      ['Earlier', ['old']],
    ],
  )
  assert.deepEqual(groupByDay([], now), [])
})

test('a row is named by its real title, never by its id', () => {
  assert.equal(rowTitle({ id: 'f36e8ec59', title: 'Ship the notes' }), 'Ship the notes')
  assert.equal(rowTitle({ id: 'f36e8ec59' }, { f36e8ec59: 'Named later' }), 'Named later')
  assert.equal(rowTitle({ id: 'f36e8ec59' }), 'Untitled chat')
  assert.equal(shortId('f36e8ec59-aaaa'), 'f36e8ec5')
})

test('the row time is a clock today and a date before that', () => {
  assert.match(relativeWhen(day(0), now), /\d/)
  assert.match(relativeWhen(day(-3), now), /[A-Za-z]/)
  assert.equal(relativeWhen(0, now), '')
  assert.equal(relativeWhen(NaN, now), '')
})

test('title hydration is capped and never reads more than three at once', async () => {
  let active = 0
  let peak = 0
  let calls = 0
  const rows = Array.from({ length: 20 }, (_, i) => ({ id: `r${i}` }))
  const read = async (row) => {
    calls += 1
    active += 1
    peak = Math.max(peak, active)
    await new Promise((resolve) => setTimeout(resolve, 1))
    active -= 1
    return `Title ${row.id}`
  }
  const titles = {}
  await hydrateTitles(rows, read, {
    onTitle: (id, title) => {
      titles[id] = title
    },
  })
  assert.equal(calls, 12)
  assert.ok(peak <= 3, `peak concurrency ${peak}`)
  assert.equal(Object.keys(titles).length, 12)
})

test('a cancelled hydration stops scheduling reads', async () => {
  let cancelled = false
  let calls = 0
  const read = async () => {
    calls += 1
    cancelled = true
    return 'x'
  }
  await hydrateTitles([{ id: 'a' }, { id: 'b' }, { id: 'c' }, { id: 'd' }], read, {
    isCancelled: () => cancelled,
  })
  assert.ok(calls <= 3, `started ${calls} reads after cancellation`)
})
// ---- the web desktop: synced rows become the desktop Session ----

test('a synced row becomes the Session its own log carries', () => {
  const events = [
    {
      seq: 1,
      payload: {
        type: 'session.created',
        session: {
          id: 'a',
          harness: 'claude',
          workspace: 'C:/work/api',
          status: 'idle',
          model: 'opus',
          effort: 'high',
          permission_mode: 'plan',
          fast: true,
          title: null,
          updated_at: 100,
          executor: 'm1',
        },
      },
    },
    {
      seq: 2,
      payload: {
        type: 'session.updated',
        session: {
          id: 'a',
          harness: 'claude',
          workspace: 'C:/work/api',
          status: 'working',
          model: 'opus',
          effort: 'high',
          permission_mode: 'plan',
          fast: true,
          title: 'Ship the notes',
          updated_at: 200,
          executor: 'm1',
        },
      },
    },
  ]
  const session = syncedSession({ id: 'a', executor: 'm1', head: 2, updatedAt: 150 }, events)
  assert.equal(session.harness, 'claude')
  assert.equal(session.workspace, 'C:/work/api')
  assert.equal(session.title, 'Ship the notes')
  assert.equal(session.status, 'working')
  assert.equal(session.model, 'opus')
  assert.equal(session.head, 2)
  assert.equal(session.updated_at, 200, 'the log is newer than the summary')
})

test('a row with no session event still opens as an idle chat', () => {
  const session = syncedSession({ id: 'a', executor: 'm1', head: 0, updatedAt: 0 }, [])
  assert.equal(session.id, 'a')
  assert.equal(session.executor, 'm1')
  assert.equal(session.status, 'idle')
  assert.equal(session.harness, null)
  assert.equal(session.title, null)
})

test('machine summaries merge by chat id and drop a tombstone', () => {
  const rows = mergeSyncedSummaries([
    {
      machine: 'm1',
      payload: {
        sessions: [
          { id: 'a', executor: 'm1', head: 3, updated_at: 10 },
          { id: 'b', executor: 'm1', head: 1, updated_at: 5 },
        ],
        tombstones: [],
      },
    },
    {
      machine: 'm2',
      payload: {
        sessions: [
          { id: 'a', executor: 'm1', head: 4, updated_at: 20 },
          { id: 'c', executor: 'm2', head: 2, updated_at: 30 },
        ],
        tombstones: [{ id: 'b' }],
      },
    },
  ])
  assert.deepEqual(rows.map((row) => row.id), ['c', 'a'])
  assert.equal(rows.find((row) => row.id === 'a').head, 4)
  assert.equal(rows.find((row) => row.id === 'a').updatedAt, 20)
})

// ---- a chat's status after it was first read ----

// A log as the range route returns it: the payload flattened beside seq.
const logged = (seq, type, extra = {}) => ({ seq, session_id: 'w1', type, ...extra })
const created = (seq, status, more = {}) =>
  logged(seq, 'session.created', {
    session: { id: 'w1', harness: 'claude', status, parent: { chat: 'lead', spawned_at: 1 }, updated_at: 10, ...more },
  })

test('a row read from its log has the status the log ends on, not the one it was created with', () => {
  // A worker's log: created while starting, then working, then waiting on an
  // approval. The status changes travel as their own event, which carries
  // no session, so a reader that kept only the last session payload stayed
  // at "starting" for good.
  const events = [
    created(0, 'starting'),
    logged(1, 'session.status_changed', { status: 'working' }),
    logged(2, 'message.delta', { turn: 0, text: 'hi' }),
    logged(3, 'session.status_changed', { status: 'waiting' }),
  ]
  const session = syncedSession({ id: 'w1', executor: 'm1', head: 4, updatedAt: 40 }, events)
  assert.equal(session.status, 'waiting')
  assert.deepEqual(session.parent, { chat: 'lead', spawned_at: 1 }, 'the team link comes from the created payload')
})

test('a summary row keeps the status, attention and parent a newer daemon sends', () => {
  const attention = { id: 'd1', kind: 'approval', since: 30, count: 1, text: null }
  const row = summaryRow({
    id: 'w1', executor: 'm1', head: 9, updated_at: 30,
    status: 'waiting', attention, attention_head: 9, parent: { chat: 'lead' },
  })
  assert.equal(row.status, 'waiting')
  assert.deepEqual(row.attention, attention)
  assert.equal(row.attention_head, 9)
  assert.deepEqual(row.parent, { chat: 'lead' })
  const none = summaryRow({ id: 'w1', executor: 'm1', head: 9, updated_at: 30, attention: null })
  assert.equal(none.attention, null, 'null is an answer: nothing waits')
  assert.equal('status' in none, false, 'a field the daemon did not send is not invented')
  const merged = mergeSyncedSummaries([
    { machine: 'm1', payload: { sessions: [{ id: 'w1', executor: 'm1', head: 9, updated_at: 30, status: 'waiting', parent: { chat: 'lead' } }] } },
  ])
  assert.equal(merged[0].status, 'waiting')
  assert.deepEqual(merged[0].parent, { chat: 'lead' })
})

test('a cached row takes the status a summary carries, and keeps its own when it carries none', () => {
  const cached = { id: 'w1', executor: 'm1', status: 'starting', head: 1, updated_at: 10, title: 'Fix it', parent: { chat: 'lead' } }
  const fresh = refreshedSession(cached, { id: 'w1', executor: 'm1', head: 9, updatedAt: 30, status: 'waiting', attention: null })
  assert.equal(fresh.status, 'waiting')
  assert.equal(fresh.attention, null)
  assert.equal(fresh.head, 9)
  assert.equal(fresh.updated_at, 30)
  assert.equal(fresh.title, 'Fix it', 'what only the log says stays')
  const older = refreshedSession(cached, { id: 'w1', executor: 'm1', head: 9, updatedAt: 5 })
  assert.equal(older.status, 'starting', 'an older daemon says nothing about status')
  assert.equal(older.updated_at, 10, 'and time never runs backwards')
})

test('a row says which bot its chat belongs to before its log is read', () => {
  const [row] = mergeSyncedSummaries([{ payload: { sessions: [{ id: 'b1', executor: 'm1', head: 4, updated_at: 40, bot_id: 'scout' }] } }])
  assert.equal(syncedSession(row).bot_id, 'scout')
  // An older computer does not say; the log still does.
  const [older] = mergeSyncedSummaries([{ payload: { sessions: [{ id: 'b1', executor: 'm1', head: 4, updated_at: 40 }] } }])
  assert.equal('bot_id' in syncedSession(older), false)
  assert.equal(syncedSession(older, [logged(0, 'session.created', { session: { id: 'b1', bot_id: 'scout' } })]).bot_id, 'scout')
})

test('a row carries when it was created and when the user last wrote, and neither runs backwards', () => {
  const sent = { id: 'w1', executor: 'm1', head: 4, updated_at: 40, created_at: 3, last_prompt_at: 12 }
  const [row] = mergeSyncedSummaries([{ payload: { sessions: [sent] } }])
  assert.equal(row.created_at, 3)
  assert.equal(row.last_prompt_at, 12)
  assert.equal(summaryRow(sent).last_prompt_at, 12)
  const cached = syncedSession(row, [logged(0, 'session.created', { session: { id: 'w1', created_at: 3, last_prompt_at: 20 } })])
  assert.equal(cached.created_at, 3)
  assert.equal(cached.last_prompt_at, 20, 'the log can be ahead of the summary')
  assert.equal(refreshedSession(cached, row).last_prompt_at, 20)
  assert.equal(refreshedSession(cached, { ...row, last_prompt_at: 30 }).last_prompt_at, 30)
  // An older computer sends neither, and nothing is invented for it.
  assert.deepEqual(lastPrompt({}, null), {})
  assert.equal('created_at' in summaryRow({ id: 'a', executor: 'm1', head: 1, updated_at: 5 }), false)
})

test('a cached row folds the events after the ones it was read from', () => {
  const cached = syncedSession({ id: 'w1', executor: 'm1', head: 1, updatedAt: 10 }, [created(0, 'starting')])
  const tail = [
    logged(1, 'session.status_changed', { status: 'working' }),
    logged(2, 'session.updated', { session: { id: 'w1', harness: 'claude', status: 'working', title: 'Renamed', updated_at: 20 } }),
    logged(3, 'session.status_changed', { status: 'stopped', reason: 'the App exited' }),
  ]
  const folded = syncedSession({ id: 'w1', executor: 'm1', head: 4, updatedAt: 25 }, tail, cached)
  assert.equal(folded.status, 'stopped')
  assert.equal(folded.last_error, 'the App exited')
  assert.equal(folded.title, 'Renamed')
  assert.deepEqual(folded.parent, { chat: 'lead', spawned_at: 1 }, 'an update without a parent keeps the team link')
  assert.equal(folded.harness, 'claude')
})

test('a limit goes from a row when it is over, by the log and by the summary', () => {
  const limit = { harness: 'claude', since: 5, reset: 90 }
  const update = (seq, more) => logged(seq, 'session.updated', { session: { id: 'w1', harness: 'claude', status: 'idle', ...more } })
  const row = { id: 'w1', executor: 'm1', head: 2, updatedAt: 10 }
  const stopped = syncedSession(row, [created(0, 'working'), update(1, { limit })])
  assert.deepEqual(stopped.limit, limit)
  assert.equal(syncedSession(row, [update(2, {})], stopped).limit, null, 'the daemon leaves it out once it is over')

  const said = summaryRow({ id: 'w1', executor: 'm1', head: 3, updated_at: 20, status: 'failed', limit })
  assert.deepEqual(refreshedSession(syncedSession(row), said).limit, limit)
  const over = summaryRow({ id: 'w1', executor: 'm1', head: 4, updated_at: 30, status: 'idle', limit: null })
  assert.equal(refreshedSession(stopped, over).limit, null)
  const older = summaryRow({ id: 'w1', executor: 'm1', head: 4, updated_at: 30 })
  assert.deepEqual(refreshedSession(stopped, older).limit, limit, 'an older daemon says nothing about it')
})

test('the rows whose log moved on are read again, newest first and a few at a time', () => {
  const rows = [
    { id: 'a', executor: 'm1', head: 10, updatedAt: 30 },
    { id: 'b', executor: 'm1', head: 4, updatedAt: 20 },
    { id: 'c', executor: 'm1', head: 7, updatedAt: 10, status: 'working' },
    { id: 'd', executor: 'm1', head: 3, updatedAt: 5 },
  ]
  const folded = new Map([['a', 5], ['b', 3], ['c', 2], ['d', 0]])
  const cached = (row) => row.id !== 'd'
  assert.deepEqual(
    staleSummaryRows(rows, { folded, cached, limit: 4 }).map((row) => row.id),
    ['a'],
    'b has folded all it has, c is told its status by the summary, d is not read yet at all',
  )
  assert.deepEqual(staleSummaryRows(rows, { folded: new Map(), cached: () => true, limit: 2 }).map((row) => row.id), ['a', 'b'])
})

test('a busy list reads only a few logs a poll, and none it read a moment ago', () => {
  // Thirty workers streaming at once: every one's head moves on every poll.
  const rows = Array.from({ length: 30 }, (_, i) => ({ id: `w${i}`, executor: 'm1', head: 100 + i, updatedAt: 1000 - i }))
  const folded = new Map(rows.map((row) => [row.id, 10]))
  const cached = () => true
  const first = staleSummaryRows(rows, { folded, cached, now: 50_000 })
  assert.equal(first.length, STALE_READS_PER_POLL)
  assert.ok(STALE_READS_PER_POLL <= 3)
  assert.deepEqual(first.map((row) => row.id), ['w0', 'w1', 'w2'], 'the newest first')
  const readAt = new Map(first.map((row) => [row.id, 50_000]))
  const next = staleSummaryRows(rows, { folded, cached, readAt, now: 55_000 })
  assert.deepEqual(next.map((row) => row.id), ['w3', 'w4', 'w5'], 'the rows just read wait their turn')
  const later = staleSummaryRows(rows, { folded, cached, readAt, now: 50_000 + STALE_REREAD_MS })
  assert.equal(later[0].id, 'w0', 'and are read again once the wait is up')
})

test('a read that brought nothing waits like any other, so it is not read on every poll', () => {
  const rows = [{ id: 'w1', executor: 'm1', head: 9, updatedAt: 10 }]
  const readAt = new Map([['w1', 1000]])
  assert.deepEqual(staleSummaryRows(rows, { folded: new Map([['w1', 3]]), cached: () => true, readAt, now: 1000 + 5000 }), [])
})

test('an open chat is left to its own poll, unless that poll is past what the row took', () => {
  const rows = [
    { id: 'open', executor: 'm1', head: 9, updatedAt: 20 },
    { id: 'shut', executor: 'm1', head: 9, updatedAt: 10 },
  ]
  const picked = staleSummaryRows(rows, { folded: new Map(), cached: () => true, watched: (row) => row.id === 'open' })
  assert.deepEqual(picked.map((row) => row.id), ['shut'])
})

test('a page folds only the events the row has not taken, and only when they follow on', () => {
  const row = { id: 'w1', executor: 'm1', head: 4, updatedAt: 25 }
  const before = syncedSession({ id: 'w1', executor: 'm1', head: 2, updatedAt: 10 }, [
    created(0, 'starting'),
    logged(1, 'session.status_changed', { status: 'working' }),
  ])
  // A page that starts at 0 (an open chat's first read) and runs past the fold.
  const page = [
    created(0, 'starting'),
    logged(1, 'session.status_changed', { status: 'working' }),
    logged(2, 'session.status_changed', { status: 'waiting' }),
    logged(3, 'message.delta', { turn: 0, text: 'hi' }),
  ]
  const fold = foldPage(before, row, page, 1)
  assert.equal(fold.session.status, 'waiting')
  assert.equal(fold.folded, 3)
  assert.equal(foldPage(fold.session, row, page, 3), null, 'a page it has taken already brings nothing')
  const gap = [logged(5, 'message.delta', { turn: 0, text: 'more' })]
  assert.equal(foldPage(fold.session, row, gap, 3), null, 'a page after a gap waits for a read from where the row stopped')
  // A page that landed late, after the row took more, does not put an older
  // status back over a newer one.
  const late = foldPage(fold.session, row, [logged(1, 'session.status_changed', { status: 'working' }), logged(4, 'session.status_changed', { status: 'stopped' })], 3)
  assert.equal(late.session.status, 'stopped')
  assert.equal(late.folded, 4)
  assert.equal(foldPage(late.session, row, [logged(2, 'session.status_changed', { status: 'working' })], 4), null)
})

/// A paired computer's log behind its range route. `skips` is RMA up to 0.6.21,
/// which leaves out the event asked for; `perPage` stands in for the byte limit.
function pairedComputer({ skips, perPage = 1 }) {
  const log = [0]
  const asked = []
  return {
    log,
    asked,
    read: async (from) => {
      asked.push(from)
      const seqs = log.filter((seq) => seq >= from + (skips ? 1 : 0)).slice(0, perPage)
      return { events: seqs.map((seq) => ({ seq })), head: log.length }
    },
  }
}

for (const skips of [true, false]) {
  test(`a paired phone gets every event, one at a time or in bursts, from ${skips ? 'an older' : 'this'} RMA`, async () => {
    // One event to a page is the hard case: a large event fills a page alone.
    const computer = pairedComputer({ skips })
    const range = createPairedRange()
    let cursor = 0
    const seen = []
    for (const burst of [1, 1, 3, 0, 1]) {
      for (let n = 0; n < burst; n += 1) computer.log.push(computer.log.length)
      for (;;) {
        const got = await range(computer.read, cursor + 1)
        const next = advanceCursor(cursor, got)
        if (next === cursor) break
        seen.push(...got.events.map((event) => event.seq))
        cursor = next
      }
    }
    assert.deepEqual(seen, [1, 2, 3, 4, 5, 6])
  })
}

test('a computer that answers exactly is asked one event back only once', async () => {
  const computer = pairedComputer({ skips: false })
  computer.log.push(1, 2)
  const range = createPairedRange()
  await range(computer.read, 1)
  await range(computer.read, 2)
  assert.deepEqual(computer.asked, [0, 1, 2])
})

test('a computer that does not answer holds up neither the others nor the next round', async () => {
  const asked = []
  let wake
  const read = (id) => {
    asked.push(id)
    return id === 'asleep' ? new Promise((_resolve, reject) => { wake = reject }) : Promise.resolve({ sessions: [id] })
  }
  const sources = createSummarySources({ setTimeout: (fn) => setImmediate(fn) })
  assert.deepEqual(await sources(['desk', 'asleep'], read), [{ machine: 'desk', payload: { sessions: ['desk'] }, failed: false }])
  assert.equal((await sources(['desk', 'asleep'], read)).length, 1)
  assert.deepEqual(asked, ['desk', 'asleep', 'desk'], 'it is not asked again while it still owes an answer')

  wake(new Error('timed out'))
  await new Promise(setImmediate)
  const later = await sources(['desk', 'asleep'], read)
  assert.deepEqual(later.find((answer) => answer.machine === 'asleep'), { machine: 'asleep', payload: null, failed: true })
})

test('a computer that fails once keeps the chats it sent last, until it is gone from the list', async () => {
  let up = true
  const read = async () => {
    if (!up) throw new Error('no answer')
    return { sessions: ['kept'] }
  }
  const sources = createSummarySources({ setTimeout: (fn) => setImmediate(fn) })
  await sources(['desk'], read)
  up = false
  assert.deepEqual(await sources(['desk'], read), [{ machine: 'desk', payload: { sessions: ['kept'] }, failed: true }])
  await sources([], read)
  assert.deepEqual(await sources(['desk'], read), [{ machine: 'desk', payload: null, failed: true }])
})

test('the first round waits for an answer instead of showing no chats', async () => {
  let answer
  const sources = createSummarySources({ setTimeout: (fn) => setImmediate(fn) })
  const round = sources(['desk'], () => new Promise((resolve) => { answer = resolve }))
  await new Promise(setImmediate)
  await new Promise(setImmediate)
  answer({ sessions: [] })
  assert.deepEqual(await round, [{ machine: 'desk', payload: { sessions: [] }, failed: false }])
})

test('a row that says what the chat is needs no log to be listed', () => {
  const [row] = mergeSyncedSummaries([{ machine: 'm1', payload: { sessions: [{
    id: 'a', executor: 'm1', head: 3, updated_at: 7, created_at: 2, harness: 'claude', title: 'Fix it', workspace: '/work/app', status: 'idle',
  }] } }])
  assert.equal(row.source, 'm1')
  const session = syncedSession(row)
  assert.deepEqual([session.harness, session.title, session.workspace, session.created_at], ['claude', 'Fix it', '/work/app', 2])
  // A rename and a move reach a row that was read from its log before.
  const moved = refreshedSession(session, { id: 'a', executor: 'm1', head: 5, updatedAt: 9, harness: 'claude', title: 'Renamed', workspace: null })
  assert.equal(moved.title, 'Renamed')
  const [left] = mergeSyncedSummaries([{ machine: 'm1', payload: { sessions: [{ id: 'a', executor: 'm1', head: 5, updated_at: 9, harness: 'claude' }] } }])
  assert.equal(refreshedSession(session, left).workspace, null, 'a chat that left its project')
  // An older computer says none of it, and nothing is made up.
  const [older] = mergeSyncedSummaries([{ machine: 'm1', payload: { sessions: [{ id: 'a', executor: 'm1', head: 5, updated_at: 9 }] } }])
  assert.equal('workspace' in older, false)
  assert.equal(refreshedSession(session, older).title, 'Fix it')
})
