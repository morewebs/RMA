import assert from 'node:assert/strict'
import test from 'node:test'
import {
  EVENTS, EVENT_NEEDS, NEEDS_NEWER, cadenceId, cronWords, draftOf, joinRoutines, lastRepository, nameFrom, needsAnEvent, newDraft,
  readAddress, readAnswer, readEvents, removeRoutine, routineLine, routinesByBot, saveRoutine, scheduleChoice, switchRoutine, whenWords,
} from './routines.js'

const HERE = 'Europe/Paris'
const recorder = (answers = {}) => {
  const calls = []
  return { calls, call: async (method, path, body) => {
    calls.push([method, path, body])
    const answer = answers[`${method} ${path}`]
    if (answer instanceof Error) throw answer
    return answer ?? {}
  } }
}
const refused = (status, message = 'no') => Object.assign(new Error(message), { status })

test('a time is said in words, whatever wrote it', () => {
  assert.match(cronWords('0 9 * * 1-5'), /^Weekdays at 9:00/)
  assert.equal(cronWords('0 * * * *'), 'Every hour')
  assert.equal(cronWords('*/30 * * * *'), 'Every 30 minutes')
  assert.equal(cronWords('0 */4 * * *'), 'Every 4 hours')
  assert.equal(cronWords('5 4 1 * *'), 'Custom time: 5 4 1 * *')
  // Three spellings of one cadence reach the console.
  for (const said of ['every4_hours', 'every_4_hours', 'Every4Hours']) assert.equal(cadenceId(said), 'every_4_hours')
  assert.equal(cadenceId('sometimes'), null)
})

test('the merged list and the lists behind it become one row each', () => {
  const rows = joinRoutines({
    rows: [
      { id: 'a', kind: 'routine', name: 'Report', what: 'Report', starts: '0 9 * * 1-5 (Asia/Tokyo)', band: 'scheduled_on', enabled: true },
      { id: 'b', kind: 'goal', name: 'Green', starts: '1 trigger(s)', band: 'event_or_manual', enabled: true, until: 'it ships' },
      { id: 'c', kind: 'check_in', name: 'Alerts', starts: 'TwiceDaily', band: 'scheduled_on', enabled: true },
      { id: 'd', kind: 'routine', name: 'Broken', starts: '0 * * * * (UTC)', band: 'warning', last_error: 'no network', enabled: true },
    ],
    goals: [{ id: 'b', triggers: [{ source: 'github', event: 'push' }], status: 'active' }],
  })
  assert.deepEqual(rows.map((row) => row.id), ['d', 'c', 'a', 'b'])
  const line = (id) => routineLine(rows.find((row) => row.id === id), HERE)
  assert.match(line('a').text, /^Weekdays at 9:00.*, Tokyo time$/)
  assert.equal(line('b').text, 'Off. Open it and pick what starts it.')
  assert.equal(line('c').text, 'Twice a day · only tells you')
  assert.deepEqual(line('d'), { text: 'Did not finish: no network', trouble: true })
  // An older machine answers without its merged list.
  const old = joinRoutines({ routines: [{ id: 'x', bot_id: 'b', name: 'X', instruction: 'Do', cron_5: '0 9 * * *', timezone: HERE, enabled: false }] })
  assert.equal(old[0].what, 'Do')
  assert.match(whenWords(old[0], HERE), /^Every day at/)
})

test('the bot that needs a look comes first, and one with only imported routines is listed', () => {
  const bots = ['a', 'b', 'c'].map((id) => ({ config: { id, name: id }, automations: id === 'c' ? [{ id: 'x' }] : [] }))
  const rows = [{ id: 1, bot_id: 'b', enabled: true }, { id: 2, bot_id: 'a', enabled: true, last_error: 'x' }]
  assert.deepEqual(routinesByBot(rows, bots).map((group) => group.id), ['a', 'b', 'c'])
})

test('a routine without a name is named after what it does', () => {
  assert.equal(nameFrom('Every weekday at 9am tell me what is stuck.'), 'Tell me what is stuck')
  assert.equal(nameFrom('Every 4 hours, look at the alerts'), 'Look at the alerts')
  assert.equal(nameFrom('look at the alerts'), 'Look at the alerts')
  assert.ok(nameFrom('word '.repeat(40)).length <= 56)
  assert.equal(nameFrom(''), '')
})

test('what a sentence says about time fills the editor, and a refusal is plain', () => {
  const draft = { does: 'act', starts: 'schedule', cron_5: '0 9 * * 1-5', timezone: HERE }
  assert.equal(readAnswer({ status: 'ready', draft }).patch.schedule, '0 9 * * 1-5')
  assert.deepEqual(readAnswer({ status: 'ready', draft: { does: 'only_tell', how_often: 'every4_hours' } }).patch, { tells: true, cadence: 'every_4_hours' })
  const event = readAnswer({ status: 'ready', draft: { ...draft, starts: 'event', event: 'check_failed', does: 'only_tell' } })
  assert.deepEqual(event, { patch: { tells: true, onEvent: true, event: 'check_failed', until: '' }, line: 'When a check fails, and it only tells you.' })
  // One this console does not know is picked by hand.
  assert.equal(readAnswer({ status: 'ready', draft: { ...draft, starts: 'event', event: 'comet_seen' } }).patch.event, '')
  assert.equal(readAnswer({ status: 'needs_more', missing: 'event', draft }).line, 'Pick what starts it, below.')
  assert.equal(readAnswer({ status: 'needs_more', missing: 'time', draft }).line, 'Pick when, below.')
  assert.deepEqual(readAnswer({ status: 'not_routine', detail: "Couldn't read that as a routine." }), { patch: null, line: '' })
  const service = readAnswer({ status: 'refused', detail: 'This Bot does not currently have access to github.', fix: 'connect_app' }, 'Scout')
  assert.equal(service.line, 'RMA cannot give Scout access to GitHub, but its App may have it. Pick when, below.')
  assert.equal(service.connect, undefined)
  assert.match(readAnswer({ status: 'refused', detail: 'Routines cannot run every 5 minute(s); minimum cadence is every 15 minutes.' }).line, /15 minutes/)
  assert.match(readAnswer({ status: 'refused', detail: 'One-shot future timestamps cannot be expressed as a repeating 5-field routine.' }).line, /repeats/)
})

test('a new routine is kept as the machine knows it', async () => {
  const api = recorder()
  const draft = { ...newDraft('scout'), text: 'Look at the builds', timezone: HERE }
  await saveRoutine(api, draft)
  await saveRoutine(api, { ...draft, tells: true, cadence: 'once_daily' })
  await saveRoutine(api, { ...draft, onEvent: true, event: 'check_failed', repository: ' acme/app ', until: 'done' })
  await saveRoutine(api, { ...draft, tells: true, onEvent: true, event: 'chat_finished', repository: 'acme/app', until: 'done' })
  assert.deepEqual(api.calls, [
    ['POST', '/routines', { bot_id: 'scout', name: 'Look at the builds', instruction: 'Look at the builds', cron_5: '0 9 * * 1-5', timezone: HERE, enabled: true }],
    ['POST', '/check-ins', { bot_id: 'scout', subject: 'Look at the builds', instruction: 'Look at the builds', cadence: 'once_daily' }],
    ['POST', '/event-routines', { bot_id: 'scout', name: 'Look at the builds', instruction: 'Look at the builds', event: { kind: 'check_failed', only_tells: false, repository: 'acme/app', until: 'done' }, enabled: true }],
    ['POST', '/event-routines', { bot_id: 'scout', name: 'Look at the builds', instruction: 'Look at the builds', event: { kind: 'chat_finished', only_tells: true }, enabled: true }],
  ])
  await assert.rejects(saveRoutine(api, { ...draft, onEvent: true }), /what starts it/)
  await assert.rejects(saveRoutine(api, { ...draft, onEvent: true, event: 'pr_opened', repository: 'acme' }), /repository/)
  await assert.rejects(saveRoutine(api, { ...draft, text: ' ' }), /what it should do/)
})

test('a change sends only what changed, and another kind replaces the old one last', async () => {
  const row = { id: 'r1', kind: 'routine', bot_id: 'scout', name: 'Report', what: 'Report', cron_5: '0 9 * * *', timezone: 'UTC', enabled: false }
  const api = recorder({ 'POST /check-ins': { check_in: { id: 'c1' } } })
  await saveRoutine(api, draftOf(row), row)
  assert.deepEqual(api.calls, [])
  await saveRoutine(api, { ...draftOf(row), schedule: '0 * * * *' }, row)
  assert.deepEqual(api.calls.splice(0), [['PATCH', '/routines/r1', { cron_5: '0 * * * *', timezone: 'UTC' }]])
  await saveRoutine(api, { ...draftOf(row), tells: true }, row)
  assert.deepEqual(api.calls.map(([method, path]) => `${method} ${path}`), ['PATCH /routines/r1', 'POST /check-ins', 'PATCH /routines/c1', 'DELETE /routines/r1'])
  assert.equal(scheduleChoice(draftOf(row)), 'days')
})

test('an older machine is named as the reason, before anything is made', async () => {
  const row = { id: 'c1', kind: 'check_in', bot_id: 'scout', name: 'Alerts', what: 'Look', cadence: 'every_hour', enabled: true }
  const api = recorder({ 'PATCH /routines/c1': refused(405), 'DELETE /routines/c1': refused(404, "routine 'c1' not found") })
  await assert.rejects(saveRoutine(api, { ...draftOf(row), tells: false }, row), { message: NEEDS_NEWER })
  assert.equal(api.calls.length, 1)
  await assert.rejects(switchRoutine(api, row, false), { message: NEEDS_NEWER })
  await assert.rejects(removeRoutine(api, row), { message: NEEDS_NEWER })
  await switchRoutine(api, { id: 'g', kind: 'goal' }, true)
  assert.deepEqual(api.calls.at(-1).slice(0, 2), ['POST', '/goals/g/resume'])
})

const EVENT_ROW = { id: 'e1', kind: 'routine', bot_id: 'scout', name: 'Builds', what: 'Find out why', cron_5: '', timezone: HERE, enabled: true, band: 'event_or_manual', event: { kind: 'check_failed', repository: 'acme/app', only_tells: false } }

test('an event routine says what it waits for, what it did and why it cannot work', () => {
  const now = Date.now()
  const line = (watch, more = {}) => routineLine({ ...EVENT_ROW, watch, ...more }, HERE)
  assert.equal(whenWords(EVENT_ROW, HERE), 'When a check fails in acme/app')
  assert.equal(line({ checked_at_ms: now }).text, 'When a check fails in acme/app · nothing yet, looked just now')
  assert.equal(line({ started_at_ms: now - 2 * 3_600_000, waiting: 3, left_out: 1 }).text, 'When a check fails in acme/app · last started 2 hours ago · 3 waiting · 1 left out')
  assert.match(line({ held: { text: 'It waits.', at_ms: now, until_ms: now + 60_000 } }).text, /It waits\.$/)
  assert.doesNotMatch(line({ held: { text: 'It waits.', at_ms: now - 60_000, until_ms: now - 1 } }).text, /It waits/)
  assert.deepEqual(line({ problem: 'GitHub is signed out.' }), { text: 'GitHub is signed out. · When a check fails in acme/app', trouble: true })
  assert.equal(line({ problem: 'GitHub is signed out.' }, { enabled: false }).trouble, false)
  assert.equal(line(null, { enabled: false, note: 'Done' }).text, 'Done')
  assert.equal(whenWords({ ...EVENT_ROW, event: { kind: 'comet_seen' } }), 'When something happens')
})

test('an event says what does not start it, and what two computers do', () => {
  const github = EVENTS.filter((each) => each.github)
  assert.equal(github.length, 4)
  for (const { id, note } of github) {
    assert.match(note, /two computers, it runs on both/)
    assert.equal(/not ones you opened yourself/i.test(note), id !== 'check_failed', id)
    // Two lines are kept for it on a phone.
    assert.ok(note.length <= 110, id)
  }
})

test('no event is shown by its engineer name', () => {
  for (const { name, note } of EVENTS) assert.doesNotMatch(`${name} ${note}`, /_|\w\.\w|webhook/i)
  for (const { short, line } of Object.values(EVENT_NEEDS)) assert.ok(short && line)
})

test('an event is changed in place, and becomes a time again', async () => {
  const api = recorder()
  await saveRoutine(api, draftOf(EVENT_ROW), EVENT_ROW)
  assert.deepEqual(api.calls, [])
  await saveRoutine(api, { ...draftOf(EVENT_ROW), tells: true }, EVENT_ROW)
  assert.deepEqual(api.calls.splice(0), [['PATCH', '/routines/e1', { event: { kind: 'check_failed', only_tells: true, repository: 'acme/app' } }]])
  await saveRoutine(api, { ...draftOf(EVENT_ROW), onEvent: false, schedule: '0 * * * *' }, EVENT_ROW)
  assert.deepEqual(api.calls.splice(0), [['PATCH', '/routines/e1', { cron_5: '0 * * * *', timezone: draftOf(EVENT_ROW).timezone }]])
  // A check that only looks takes another kind of record: it is swapped in one step.
  const check = { id: 'c1', kind: 'check_in', bot_id: 'scout', name: 'Alerts', what: 'Look', cadence: 'every_hour', enabled: false }
  await saveRoutine(api, { ...draftOf(check), onEvent: true, event: 'issue_assigned' }, check)
  assert.deepEqual(api.calls, [['POST', '/event-routines', { bot_id: 'scout', name: 'Alerts', instruction: 'Look', event: { kind: 'issue_assigned', only_tells: true }, enabled: false, replaces: 'c1' }]])
})

test('a routine from before events worked stays off until its event is picked', async () => {
  const old = { id: 'g1', kind: 'goal', bot_id: 'scout', name: 'Green', what: 'Fix it', triggers: [{ source: 'github', event: 'check_run.failed' }], event: { kind: 'check_failed', only_tells: false }, enabled: false, status: 'paused', until: 'it ships' }
  assert.equal(needsAnEvent(old), true)
  const draft = draftOf(old)
  assert.deepEqual([draft.onEvent, draft.event, draft.repository, draft.until], [true, 'check_failed', '', 'it ships'])
  const api = recorder({ 'POST /event-routines': { routine: { id: 'e2' } } })
  await assert.rejects(saveRoutine(api, draft, old), /repository/)
  assert.equal(await saveRoutine(api, { ...draft, repository: 'acme/app' }, old), 'e2')
  assert.equal(api.calls.length, 1)
  assert.deepEqual([api.calls[0][2].enabled, api.calls[0][2].replaces], [true, 'g1'])
  // One with an event nobody can be sure of has none filled in.
  assert.equal(draftOf({ ...old, event: undefined }).event, '')
  // A goal a bot keeps for itself needs none, and its words can be changed.
  const own = { ...old, triggers: [], event: undefined }
  assert.equal(needsAnEvent(own), false)
  const calls = recorder()
  await saveRoutine(calls, { ...draftOf(own), text: 'Fix it soon' }, own)
  assert.deepEqual(calls.calls, [['PATCH', '/routines/g1', { instruction: 'Fix it soon' }]])
})

test('an older machine is named when it knows no events', async () => {
  const draft = { ...newDraft('scout'), text: 'Look', onEvent: true, event: 'chat_finished' }
  const api = recorder({ 'POST /event-routines': refused(404, 'HTTP 404'), 'GET /event-routines': refused(404, 'HTTP 404'), 'PATCH /routines/r1': refused(422, 'HTTP 422') })
  await assert.rejects(saveRoutine(api, draft), { message: NEEDS_NEWER })
  await assert.rejects(readEvents(api), { message: NEEDS_NEWER })
  const row = { id: 'r1', kind: 'routine', bot_id: 'scout', name: 'Look', what: 'Look', cron_5: '0 9 * * *', timezone: HERE, enabled: true }
  await assert.rejects(saveRoutine(api, { ...draftOf(row), onEvent: true, event: 'chat_finished' }, row), { message: NEEDS_NEWER })
})

test('what each event needs is known by its name, and an address only where it may be seen', async () => {
  const api = recorder({
    'GET /event-routines': { events: [{ kind: 'check_failed', ready: false, needs: 'gh_missing' }, { kind: 'chat_finished', ready: true, needs: null }], repositories: ['acme/app'] },
    'GET /event-routines/e1/address': { url: 'http://127.0.0.1:1/routines/e1?key=k' }, 'GET /event-routines/e2/address': refused(403),
  })
  assert.deepEqual(await readEvents(api), { needs: { check_failed: 'gh_missing', chat_finished: null }, repositories: ['acme/app'] })
  assert.match(await readAddress(api, 'e1'), /key=k$/)
  assert.equal(await readAddress(api, 'e2'), null)
  assert.equal(typeof lastRepository(), 'string')
})
