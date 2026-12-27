import assert from 'node:assert/strict'
import test from 'node:test'
import {
  NEEDS_NEWER, cadenceId, cronWords, draftOf, joinRoutines, nameFrom, newDraft, readAnswer, removeRoutine, routineLine, routinesByBot,
  saveRoutine, scheduleChoice, switchRoutine, whenWords,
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
  assert.equal(line('b').text, 'Not automatic yet: when GitHub says push · until it ships')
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
  assert.equal(readAnswer({ status: 'ready', draft: { ...draft, starts: 'event' } }).patch.onEvent, true)
  assert.equal(readAnswer({ status: 'needs_more', missing: 'time', draft }).line, 'Pick when, below.')
  assert.deepEqual(readAnswer({ status: 'not_routine', detail: "Couldn't read that as a routine." }), { patch: null, line: '' })
  const service = readAnswer({ status: 'refused', detail: 'This Bot does not currently have access to github.', fix: 'connect_app' }, 'Scout')
  assert.equal(service.line, 'RMA cannot give Scout access to GitHub, but its App may have it. Pick when, below.')
  assert.equal(service.connect, undefined)
  assert.match(readAnswer({ status: 'refused', detail: 'Routines cannot run every 5 minute(s); minimum cadence is every 15 minutes.' }).line, /15 minutes/)
  assert.match(readAnswer({ status: 'refused', detail: 'One-shot future timestamps cannot be expressed as a repeating 5-field routine.' }).line, /repeats/)
})

test('a new routine is kept as the machine knows it', async () => {
  const api = recorder({ 'POST /goals': { goal: { id: 'g' } } })
  const draft = { ...newDraft('scout'), text: 'Look at the builds', timezone: HERE }
  await saveRoutine(api, draft)
  await saveRoutine(api, { ...draft, tells: true, cadence: 'once_daily' })
  await saveRoutine(api, { ...draft, onEvent: true, event: 'push', until: 'done' })
  assert.deepEqual(api.calls, [
    ['POST', '/routines', { bot_id: 'scout', name: 'Look at the builds', instruction: 'Look at the builds', cron_5: '0 9 * * 1-5', timezone: HERE, enabled: true }],
    ['POST', '/check-ins', { bot_id: 'scout', subject: 'Look at the builds', instruction: 'Look at the builds', cadence: 'once_daily' }],
    ['POST', '/goals', { bot_id: 'scout', title: 'Look at the builds', instruction: 'Look at the builds', success_criteria: 'done', ends_when_met: true, recurring: false }],
    ['POST', '/goals/g/triggers', { source: 'github', event: 'push' }],
  ])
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
