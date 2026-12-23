import assert from 'node:assert/strict'
import test from 'node:test'
import {
  agentsProblem, buttonName, connectionNotice, duration, entryView, epochMs, foldActivity, foldTasks, mergeEntry,
  newLinkProblem, problem, readState, signedInSince, signInEnded, taskStatus,
} from './view.js'

const NOW = Date.UTC(2026, 11, 23, 12)
const online = { state: 'online', can_manage: true, privacy_mode: 'cloud_features' }
const state = (extra) => readState({ enabled: true, access: 'full', cloud: online, endpoint: { id: 'e', url: 'https://x.test/mcp' }, ...extra })
const entry = (id, at, extra) => ({ id, at, status: 'done', ...extra })
const ids = (rows) => rows.map(({ id }) => id)

test('an answer with missing or broken parts still gives a page that can be used', () => {
  const read = readState({ enabled: true, access: 'root', agents: null, tasks: [null, { id: 't' }], activity: [{}, { id: 'a', status: 'odd', undo: 'maybe' }] })
  assert.equal(read.access, 'full')
  assert.deepEqual([read.link, read.agents, read.agentsError], [null, [], null])
  assert.deepEqual(ids(read.tasks), ['t'])
  assert.deepEqual(read.activity.map(({ id, status, undo, agent }) => [id, status, undo, agent]), [['a', 'done', 'none', 'An assistant']])
  assert.throws(() => readState({ error: 'x' }), /cannot read/)
  assert.throws(() => readState(null), /cannot read/)
})

test('times are read in seconds, milliseconds and as dates', () => {
  assert.equal(epochMs(NOW), NOW)
  assert.equal(epochMs(NOW / 1000), NOW)
  assert.equal(epochMs(String(NOW / 1000)), NOW)
  assert.equal(epochMs('2026-12-23T12:00:00Z'), NOW)
  for (const nothing of [null, undefined, 0, 'soon', Number.NaN]) assert.equal(epochMs(nothing), 0)
})

test('connected assistants keep their order while they work', () => {
  const agents = [
    { client_id: 'b', name: 'ChatGPT', first_seen_at: 200, last_seen_at: 900 },
    { client_id: 'a', name: 'Claude', first_seen_at: 100, last_seen_at: 300 },
  ]
  assert.deepEqual(ids(state({ agents }).agents), ['a', 'b'])
  agents[1].last_seen_at = 1000
  assert.deepEqual(ids(state({ agents: agents.reverse() }).agents), ['a', 'b'])
})

test('a command that ends stays in its place, and new ones join below', () => {
  const task = (id, startedAt, running = true) => ({ id, startedAt, running })
  const first = foldTasks([], [task('old', 1, false), task('two', 20), task('one', 10)], NOW)
  assert.deepEqual(ids(first), ['one', 'two'], 'one that ended before the page opened is not listed')
  const next = foldTasks(first, [task('three', 5), task('two', 20)], NOW)
  assert.deepEqual(next.map(({ id, running }) => [id, running]), [['one', false], ['two', true], ['three', true]])
  const rest = [task('two', 20), task('three', 5)]
  assert.deepEqual(ids(foldTasks(foldTasks(next, rest, NOW + 3000), rest, NOW + 19_000)), ['one', 'two', 'three'])
  assert.deepEqual(ids(foldTasks(next, rest, NOW + 21_000, true)), ['one', 'two', 'three'], 'not while the pointer is there')
  assert.deepEqual(ids(foldTasks(next, rest, NOW + 21_000)), ['two', 'three'])
})

test('new activity waits while somebody reads, and rows on screen still update', () => {
  const shown = [entry('b', 20, { status: 'running' }), entry('a', 10)]
  const incoming = [entry('d', 40), entry('c', 30), entry('b', 20, { status: 'failed' }), entry('a', 10)]
  const reading = foldActivity(shown, incoming, true)
  assert.deepEqual(ids(reading.shown), ['b', 'a'])
  assert.equal(reading.shown[0].status, 'failed')
  assert.equal(reading.waiting, 2)
  assert.deepEqual(foldActivity(shown, incoming, false), { shown: incoming, waiting: 0 })
  assert.deepEqual(ids(foldActivity([], incoming, true).shown), ['d', 'c', 'b', 'a'])
})

test('older rows that were asked for join below even while reading', () => {
  const folded = foldActivity([entry('b', 20)], [entry('c', 30), entry('b', 20), entry('a', 10)], true)
  assert.deepEqual([ids(folded.shown), folded.waiting], [['b', 'a'], 1])
})

test('a row that fell off the end of the list stays while it is read', () => {
  const folded = foldActivity([entry('b', 20), entry('a', 10)], [entry('c', 30), entry('b', 20)], true)
  assert.deepEqual([ids(folded.shown), folded.waiting], [['b', 'a'], 1])
})

test('an entry read by itself updates its row, and never puts an older answer back', () => {
  const shown = [entry('b', 20, { status: 'running', undo: 'none' }), entry('a', 10, { undo: 'available' })]
  const undone = mergeEntry(shown, entry('a', 10, { undo: 'undone' }))
  assert.deepEqual(undone.map(({ undo }) => undo), ['none', 'undone'])
  assert.equal(mergeEntry(undone, entry('a', 10, { undo: 'available' }))[1].undo, 'undone')
  const ended = mergeEntry(shown, entry('b', 20, { status: 'failed', undo: 'none' }))
  assert.equal(ended[0].status, 'failed')
  assert.equal(mergeEntry(ended, entry('b', 20, { status: 'running', undo: 'none' }))[0].status, 'failed')
  assert.deepEqual(mergeEntry(shown, entry('z', 5, { undo: 'none' })), shown, 'one that is not shown is not added')
  // The row stays right once the list no longer reaches it.
  assert.equal(foldActivity(undone, [entry('c', 30)], true).shown[1].undo, 'undone')
})

test('a command that ran and failed is told apart from one that worked', () => {
  const view = (extra) => entryView({ tool: 'Bash', status: 'done', exitCode: null, added: null, removed: null, undo: 'none', ...extra })
  assert.deepEqual([view({ exitCode: 0 }).status, view({ exitCode: 0 }).tone], ['Done', 'quiet'])
  assert.deepEqual([view({ exitCode: 1 }).status, view({ exitCode: 1 }).tone], ['Exit code 1', 'bad'])
  assert.deepEqual([view({ status: 'running' }).status, view({ status: 'running' }).tone], ['Running', 'live'])
  assert.equal(view({ tool: 'Edit', undo: 'undone', added: 2 }).status, 'Undone')
  assert.deepEqual(view({ tool: 'Edit', added: 2 }).changes, { added: 2, removed: 0 })
  assert.equal(view({}).changes, null)
  assert.equal(view({ tool: 'NewTool' }).verb, 'NewTool')
})

test('how long a command has run, and how it ended', () => {
  assert.equal(taskStatus({ running: true, startedAt: NOW - 95_000 }, NOW), 'Running for 1 min 35 s')
  assert.equal(taskStatus({ running: false, exitCode: 0 }, NOW), 'Finished')
  assert.equal(taskStatus({ running: false, exitCode: 2 }, NOW), 'Ended with exit code 2')
  assert.equal(taskStatus({ running: false, exitCode: null }, NOW), 'Ended')
  assert.deepEqual([duration(400), duration(120_000), duration(3_720_000), duration(-1)], ['under a second', '2 min', '1 h 2 min', ''])
})

test('the page names the one thing that keeps assistants out', () => {
  const need = (extra, account) => connectionNotice(state(extra), account)
  const cloud = (extra) => ({ cloud: { ...online, ...extra } })
  assert.equal(need({}, { state: 'online' }), null)
  assert.equal(need({ enabled: false }, null), null)
  assert.equal(need({}, { state: 'signed-out' }).need, 'sign-in')
  assert.match(need({}, { state: 'revoked' }).text, /ended/)
  assert.match(need({ enabled: false }, { state: 'signed-out' }).text, /first/)
  assert.equal(need(cloud({ privacy_mode: 'e2ee' }), null).need, 'allow')
  assert.equal(need({ enabled: false, ...cloud({ privacy_mode: 'e2ee' }) }, null), null, 'the switch asks, not a notice')
  assert.match(need(cloud({ state: 'offline' }), null).text, /still works/)
  assert.equal(need({ endpoint: null }, null).need, 'link')
  const endpoint = (state) => ({ endpoint: { id: 'e', url: 'https://x.test/mcp', state } })
  assert.equal(need(endpoint('on'), null), null)
  assert.match(need(endpoint('paused'), null).text, /paused/)
  assert.match(need(endpoint('gone'), null).text, /deleted/)
  assert.equal(state(endpoint('gone')).link, null, 'a deleted link is not offered for copying')
  assert.match(need({ enabled: false, ...cloud({ can_manage: false }) }, null).text, /with a code/)
})

test('an account sign-in that ended asks for a new one while the computer is still connected', () => {
  const agents_error = { code: 'signed_out', message: 'Sign in first.' }
  const ended = state({ agents_error })
  assert.equal(signInEnded(ended, null, NOW), true)
  assert.match(agentsProblem(ended.agentsError), /Sign in again/)
  const notice = connectionNotice(ended, { state: 'online' }, { signInEnded: true })
  assert.deepEqual([notice.need, notice.again], ['sign-in', true])
  assert.match(connectionNotice(ended, { state: 'online' }, { signInEnded: true, signingIn: true }).text, /in your browser/)
  assert.match(connectionNotice(state({ enabled: false, agents_error }), null, { signInEnded: true }).text, /turn this on/)
  const joined = state({ cloud: { ...online, can_manage: false } })
  assert.match(connectionNotice(joined, null, { signInEnded: true }).text, /with a code/, 'signing in again would not help')
})

test('a refused action counts as an ended sign-in until the service has asked again', () => {
  const refused = { at: NOW, revision: 2 }
  assert.equal(signInEnded(state(), refused, NOW + 3000, 2), true)
  assert.equal(signInEnded(state(), refused, NOW + 60_000, 2), false)
  assert.equal(signInEnded(state(), refused, NOW + 3000, 3), false, 'signing in again settles it at once')
  assert.equal(signInEnded(state(), { at: NOW, revision: undefined }, NOW + 3000, undefined), true, 'a daemon that does not count')
  assert.deepEqual([signedInSince(refused, 3), signedInSince(refused, 2), signedInSince(null, 3)], [true, false, false])
  assert.equal(signInEnded(state(), null, NOW), false)
  for (const code of ['unreachable', 'cloud_unreachable', 'gateway_too_old']) {
    assert.equal(signInEnded(state({ agents_error: { code, message: 'x' } }), null, NOW), false)
  }
  assert.match(agentsProblem('gateway_too_old'), /not available/)
  assert.match(agentsProblem('unreachable'), /keeps trying/)
})

test('a new link that could not be made says why the page is off', () => {
  const failure = Object.assign(new Error('x'), { status: 409, code: 'turned_off' })
  assert.equal(newLinkProblem(failure, state()), null, 'the old link is still there')
  assert.equal(newLinkProblem(failure, null), null)
  assert.match(newLinkProblem(failure, state({ enabled: false, endpoint: null })), /old link was removed.*Turn this on again/)
  assert.match(newLinkProblem(failure, state({ enabled: false })), /turned off while/)
})

test('a button says what it acts on, starting with the words it shows', () => {
  assert.equal(buttonName('Disconnect', 'Claude'), 'Disconnect Claude')
  assert.equal(buttonName('Disconnect it:', 'Claude'), 'Disconnect it: Claude')
  assert.equal(buttonName('New link'), undefined)
})

test('a refusal says what to do, in this page’s words', () => {
  const refused = (code, message = 'x') => Object.assign(new Error(message), { status: 409, code })
  assert.match(problem(refused('changed_since')), /changed after/)
  assert.match(problem(refused('cannot_undo')), /not kept/)
  assert.match(problem(refused('not_running')), /already ended/)
  assert.match(problem(refused('still_running')), /Some of this command.*task manager/)
  assert.match(problem(refused('some_still_running')), /Some commands.*task manager/)
  const why = Object.assign(refused('cannot_undo', 'The file was too large to keep.'), { body: { not_undoable: 'too_large' } })
  assert.equal(problem(why), 'The file was too large to keep.')
  assert.match(problem(refused('gateway_too_old')), /not available from moreweb yet/)
  assert.match(problem(Object.assign(new Error('HTTP 404'), { status: 404 })), /open it again/)
  assert.match(problem(refused('something_new', 'The disk is full')), /The disk is full/)
})
