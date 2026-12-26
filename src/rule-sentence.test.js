import assert from 'node:assert/strict'
import test from 'node:test'
import { openedSchedule, scheduleTrigger, whenSentence } from './automation.js'
import { readRule } from './rule-sentence.js'

// A Wednesday afternoon. Every moment below is built in the same calendar, so
// the cases hold in any time zone.
const now = new Date(2026, 11, 23, 14, 7).getTime()
const at = (month, day, hour, minute = 0, year = 2026) => new Date(year, month - 1, day, hour, minute).getTime()

const context = {
  machines: [
    { id: 'm-this', name: 'morewebdev', status: 'online', this_machine: true },
    { id: 'm-box', name: 'build-box', status: 'online' },
    { id: 'm-old', name: 'attic', status: 'waiting' },
  ],
  projects: ['website', 'api', 'c++ (2024)'],
  apps: ['claude', 'codex'],
  defaults: { harness: 'claude', machineId: 'm-this' },
  now,
}
const read = (sentence, over = {}) => readRule(sentence, { ...context, ...over })

// What the rule would store, through the form's own two steps.
const stored = (sentence) => {
  const { cadence, time, days } = openedSchedule({ schedule: read(sentence).schedule })
  return scheduleTrigger(cadence, time, days)
}
const says = (sentence) => whenSentence(stored(sentence))

test('a schedule on weekdays or one day is the one that was written', () => {
  const weekday = read('Every weekday at 6pm check failing tests in website')
  assert.equal(weekday.task, 'check failing tests in website')
  assert.equal(weekday.name, 'Check failing tests in website')
  assert.equal(weekday.project, 'website')
  assert.deepEqual(weekday.notes, [])
  assert.deepEqual(stored('Every weekday at 6pm check failing tests in website'), { kind: 'schedule', cron: '0 18 * * 1-5' })

  const monday = read('Every Monday at 9am summarise open issues')
  assert.equal(monday.task, 'summarise open issues')
  assert.deepEqual(monday.notes, [])
  assert.equal(says('Every Monday at 9am summarise open issues'), 'Every Monday at 09:00')

  const daily = read('every day at 09:00 triage new issues')
  assert.equal(daily.task, 'triage new issues')
  assert.deepEqual(daily.notes, [])
  assert.deepEqual(stored('every day at 09:00 triage new issues'), { kind: 'schedule', time: '09:00' })
})

test('what a rule cannot do is named, and no schedule takes its place', () => {
  const last = read('on the last Friday of the month write a report')
  assert.equal(last.task, 'write a report')
  assert.equal(last.schedule.cadence, null)
  assert.equal(last.notes.length, 1)
  assert.match(last.notes[0], /cannot run “on the last Friday of the month”/)

  for (const [words, sentence] of [
    ['On the first Monday of each month', 'On the first Monday of each month at 10am write a summary'],
    ['on the 15th', 'on the 15th write a report'],
    ['monthly', 'monthly write a report'],
    ['every other friday', 'every other friday write a report'],
    ['every 2 weeks', 'every 2 weeks on Monday write a report'],
    ['every 3 days', 'every 3 days clean up'],
    ['every 48 hours', 'every 48 hours clean up'],
    ['every quarter', 'every quarter write a report'],
    ['twice a day', 'twice a day clean up'],
    ['every 30 minutes between 9am and 5pm', 'every 30 minutes between 9am and 5pm check the site'],
  ]) {
    const draft = read(sentence)
    assert.equal(draft.schedule.cadence, null, sentence)
    assert.ok(draft.notes[0].includes(`“${words}”`), `${sentence}: ${draft.notes[0]}`)
  }
})

test('one rule has one schedule: two are named, not cut to one', () => {
  for (const sentence of [
    'every day at 9am and 5pm triage',
    'Every Mon at 9am and Fri at 5pm do x',
    'every 30 minutes on weekdays check the site',
  ]) {
    const draft = read(sentence)
    assert.equal(draft.schedule.cadence, null, sentence)
    assert.match(draft.notes[0], /one schedule/, sentence)
  }
})

test('a limit the rule would run without is said', () => {
  const until = read('every weekday at 6pm until March check the tests')
  assert.equal(until.schedule.cadence, 'weekdays')
  assert.equal(until.task, 'check the tests')
  assert.match(until.notes[0], /cannot follow “until March”/)
})

test('another time zone is named and its hour is not taken for ours', () => {
  for (const [zone, sentence] of [
    ['UTC', 'every weekday at 9am UTC triage'],
    ['London time', 'every weekday at 9am London time triage'],
  ]) {
    const draft = read(sentence)
    assert.equal(draft.schedule.cadence, 'weekdays')
    assert.equal(draft.schedule.time, '')
    assert.equal(draft.task, 'triage')
    assert.ok(draft.notes[0].includes(`not “${zone}”`), draft.notes[0])
  }
  assert.equal(read('every weekday at 9am local time triage').schedule.time, '09:00')
})

test('days are read in the ways people write them', () => {
  for (const [sentence, when] of [
    ['every monday, wednesday and friday at 9:30 am run the tests', 'Every Monday, Wednesday and Friday at 09:30'],
    ['every tue & thu at 8am run the tests', 'Every Tuesday and Thursday at 08:00'],
    ['Mon-Fri at 18:00 run the tests', 'Every weekday at 18:00'],
    ['Monday to Friday at 18:00 run the tests', 'Every weekday at 18:00'],
    ['on working days at 6 p.m. run the tests', 'Every weekday at 18:00'],
    ['on Mondays at 9am run the tests', 'Every Monday at 09:00'],
    ['weekly on Friday at 4pm run the tests', 'Every Friday at 16:00'],
    ['every weekend at 10am run the tests', 'Every Saturday and Sunday at 10:00'],
    ['daily at 7:15 run the tests', 'Every day at 07:15'],
    ['every day except Friday at 10am run the tests', 'Every Monday, Tuesday, Wednesday, Thursday, Saturday and Sunday at 10:00'],
    ['every 30 minutes run the tests', 'Every 30 minutes'],
    ['hourly run the tests', 'Every 60 minutes'],
    ['every 2 hours run the tests', 'Every 120 minutes'],
  ]) {
    assert.equal(says(sentence), when, sentence)
    assert.equal(read(sentence).task, 'run the tests', sentence)
    assert.deepEqual(read(sentence).notes, [], sentence)
  }
})

test('a time of day is read in the ways people write it', () => {
  for (const [words, time] of [
    ['6pm', '18:00'], ['6 p.m.', '18:00'], ['6:30pm', '18:30'], ['12am', '00:00'], ['12pm', '12:00'],
    ['18.30', '18:30'], ['0600', '06:00'], ['18', '18:00'], ['noon', '12:00'], ['midnight', '00:00'],
    ['6 in the evening', '18:00'], ['half past 6 in the evening', '18:30'], ['7 in the morning', '07:00'],
  ]) {
    const draft = read(`every weekday at ${words} run the tests`)
    assert.equal(draft.schedule.time, time, words)
    assert.equal(draft.task, 'run the tests', words)
  }
  assert.equal(read('every morning at 8 triage').schedule.time, '08:00')
  assert.equal(read('every evening at 6:30 triage').schedule.time, '18:30')
})

test('a time that is missing, open or impossible is asked for', () => {
  for (const [sentence, note] of [
    ['every weekday run the tests', /no time of day/],
    ['every night run the tests', /no time of day/],
    ['every Monday at 9 run the tests', /“at 9” can be morning or evening/],
    ['every day at 12 run the tests', /“at 12” can be noon or midnight/],
    ['every day at 25:00 run the tests', /“25:00” is not a time of day/],
  ]) {
    const draft = read(sentence)
    assert.equal(draft.schedule.time, '', sentence)
    assert.match(draft.notes[0], note, sentence)
    assert.equal(draft.task, 'run the tests', sentence)
  }
})

test('one day is once, and never one that has passed', () => {
  for (const [sentence, moment] of [
    ['tomorrow at 9am run the release', at(12, 24, 9)],
    ['today at 5pm run the release', at(12, 23, 17)],
    ['on Monday at 9am run the release', at(12, 28, 9)],
    ['on Wednesday at 9am run the release', at(12, 30, 9)],
    ['Dec 30 at 5pm run the release', at(12, 30, 17)],
    ['on 5 January at 08:00 run the release', at(1, 5, 8, 0, 2027)],
    ['2026-12-31 at 18:00 run the release', at(12, 31, 18)],
    ['in 20 minutes run the release', at(12, 23, 14, 27)],
  ]) {
    const { schedule, task, notes } = read(sentence)
    assert.equal(schedule.cadence, 'once', sentence)
    assert.equal(schedule.onceAt, moment, sentence)
    assert.equal(task, 'run the release', sentence)
    assert.deepEqual(notes, [], sentence)
  }
  const past = read('2026-12-22 at 09:00 run the release')
  assert.equal(past.schedule.onceAt, null)
  assert.match(past.notes[0], /not a date and time to come/)
})

test('the task keeps its own words and none of the rule', () => {
  for (const [sentence, task] of [
    ['Create a rule: every day at 09:00 triage new issues', 'triage new issues'],
    ['make an automation that every weekday at 6pm runs the tests', 'runs the tests'],
    ['Every day at 09:00, open a chat to summarize changes.', 'summarize changes'],
    ['check failing tests in website every weekday at 6pm', 'check failing tests in website'],
    ['every weekday at 6pm run the tests then fix failures', 'run the tests then fix failures'],
    ['summarise what changed today every weekday at 6pm', 'summarise what changed today'],
    ['every day at 6pm look at the first Monday report', 'look at the first Monday report'],
    ['check that May release notes are ready every Friday at noon', 'check that May release notes are ready'],
    ['write a weekly report', 'write a weekly report'],
  ]) assert.equal(read(sentence).task, task, sentence)
})

test('a sentence with no schedule opens the form and says so', () => {
  const draft = read('triage new issues')
  assert.equal(draft.schedule.cadence, null)
  assert.equal(draft.task, 'triage new issues')
  assert.match(draft.notes[0], /does not say when/)
  const timed = read('triage new issues at 9am')
  assert.equal(timed.schedule.cadence, null)
  assert.equal(timed.schedule.time, '09:00')
  assert.match(timed.notes[0], /on which days/)
})

test('a webhook starts a rule, and other events are named', () => {
  const hook = read('when a webhook arrives, open a chat with codex to triage the issue')
  assert.equal(hook.kind, 'webhook')
  assert.equal(hook.schedule, null)
  assert.equal(hook.harness, 'codex')
  assert.equal(hook.task, 'triage the issue')
  assert.deepEqual(hook.notes, [])

  const event = read('when CI fails, open a chat to fix it')
  assert.equal(event.schedule.cadence, null)
  assert.equal(event.task, 'fix it')
  assert.match(event.notes[0], /cannot start “when CI fails”/)
})

test('an App or a machine that is not there is named, not replaced in silence', () => {
  const both = read('every weekday at 6pm with Codex on build-box check the tests')
  assert.equal(both.harness, 'codex')
  assert.equal(both.machineId, 'm-box')
  assert.equal(both.task, 'check the tests')

  const missing = read('every weekday at 6pm using grok check the tests')
  assert.equal(missing.harness, 'claude')
  assert.match(missing.notes[0], /Grok Build is not ready/)

  const asleep = read('every weekday at 6pm on attic check the tests')
  assert.equal(asleep.machineId, 'm-this')
  assert.match(asleep.notes[0], /attic is not online/)
})

test('an App is not found inside another word', () => {
  assert.equal(read('every day at 9am check the api with care', { apps: ['claude', 'pi'] }).harness, 'claude')
})

test('names are user data: a metacharacter never breaks the reading', () => {
  assert.equal(read('every weekday at 6pm check c++ (2024)').project, 'c++ (2024)')
  assert.equal(read('every weekday at 6pm check website').project, 'website')
})

test('nothing at all is still an answer', () => {
  for (const empty of ['', '   ', null, undefined]) {
    assert.equal(read(empty).task, '')
    assert.equal(read(empty).schedule.cadence, null)
  }
})
