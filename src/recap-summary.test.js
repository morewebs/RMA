import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { test } from 'node:test'

import {
  addDays,
  appName,
  dayKey,
  formatCount,
  formatDuration,
  mergedSeconds,
  mondayOf,
  previousWeekStart,
  shouldAutoShow,
  summarize,
  weekRangeLabel,
} from './recap-summary.js'

const monday = new Date(2026, 11, 7)
const stamp = (day, hour = 0) => new Date(2026, 11, 7 + day, hour).getTime() / 1000
const turn = (app, project, start, end, counts = {}) => ({ app, project, start, end, ...counts })

test('the recap covers the last completed local Monday through Sunday', () => {
  const now = new Date(2026, 11, 16, 12)
  assert.equal(dayKey(mondayOf(now)), '2026-12-14')
  assert.equal(dayKey(previousWeekStart(now)), '2026-12-07')
  assert.equal(dayKey(previousWeekStart(new Date(2027, 0, 4))), '2026-12-28')
})

test('advancing seven calendar days crosses both DST changes at local midnight', () => {
  // A separate process keeps tests of local-time boundaries in the host zone.
  const moduleUrl = new URL('./recap-summary.js', import.meta.url).href
  const script = `
    import { addDays, dayKey } from ${JSON.stringify(moduleUrl)};
    const dates = process.env.TZ === 'America/Havana'
      ? [new Date(2026, 2, 8, 12)]
      : [new Date(2026, 2, 23), new Date(2026, 9, 19)];
    console.log(JSON.stringify(dates.map((start) => {
      const end = addDays(start, 7);
      return [dayKey(end), end.getHours(), (end - start) / 3600000];
    })));
  `
  const checkZone = (TZ) => JSON.parse(execFileSync(process.execPath, ['--input-type=module', '-e', script], {
    env: { ...process.env, TZ },
    encoding: 'utf8',
  }))
  assert.deepEqual(checkZone('Europe/Paris'), [
    ['2026-03-30', 0, 167],
    ['2026-10-26', 0, 169],
  ])
  assert.deepEqual(checkZone('America/Havana').map(([date, hour]) => [date, hour]), [['2026-03-15', 0]])
})

test('automatic display starts on Monday at 8 local and remembers this Monday', () => {
  assert.equal(shouldAutoShow(new Date(2026, 11, 14, 7, 59), ''), false)
  assert.equal(shouldAutoShow(new Date(2026, 11, 14, 8), '2026-12-07'), true)
  assert.equal(shouldAutoShow(new Date(2026, 11, 14, 18), ''), true)
  assert.equal(shouldAutoShow(new Date(2026, 11, 14, 18), '2026-12-14'), false)
  assert.equal(shouldAutoShow(new Date(2026, 11, 13, 11), ''), false)
  assert.equal(shouldAutoShow(new Date(2026, 11, 15, 11), ''), false)
})

test('wall time merges overlapping and touching intervals without changing source order', () => {
  const turns = [
    { start: 210, end: 220 },
    { start: 110, end: 130 },
    { start: 99, end: 90 },
    { start: 100, end: 160 },
    { start: 160, end: 200 },
    { start: 270, end: 270 },
  ]
  assert.equal(mergedSeconds(turns), 110)
  assert.equal(mergedSeconds([]), 0)
  assert.equal(turns[0].start, 210)
})

test('start time assigns the whole turn to a week, and Monday starts a new week', () => {
  const turns = [
    turn('codex', 'Elsewhere', stamp(-1, 23), stamp(0, 1)),
    turn('claude', 'Local', stamp(0), stamp(0, 2), { files_changed: 2, lines_added: 5, lines_removed: 3, commands_run: 2, questions: 1 }),
    turn('codex', 'Local', stamp(0, 1), stamp(0, 3), { files_changed: 1 }),
    turn('claude', '', stamp(6, 23), stamp(7, 2)),
    turn('codex', 'Elsewhere', stamp(7), stamp(7, 2)),
  ]
  const decisions = [
    { date: stamp(-1), decision: 'deny' },
    { date: stamp(0), decision: 'allow' },
    { date: stamp(3), decision: 'always' },
    { date: stamp(5), decision: 'timeout' },
    { date: stamp(6, 23), decision: 'deny' },
    { date: stamp(7), decision: 'allow' },
  ]
  const summary = summarize({ turns, decisions }, monday)
  assert.deepEqual(summary, {
    weekStart: monday,
    weekEnd: new Date(stamp(7) * 1000 - 1000),
    totalMinutes: 360,
    turnCount: 3,
    filesChanged: 3,
    linesAdded: 5,
    linesRemoved: 3,
    commandsRun: 2,
    questions: 1,
    permissionsAllowed: 2,
    permissionsDenied: 1,
    topAppId: 'claude',
    topApp: 'Claude Code',
    topProject: 'Local',
    busiestDay: 'Monday',
    longestTurnMinutes: 180,
  })
  assert.equal(summarize({ turns: [turns[0], turns.at(-1)], decisions }, monday), null)
})

test('ties prefer App ID, project name, and Monday-first day order', () => {
  const turns = [
    turn('codex', 'Zulu', stamp(6), stamp(6)),
    turn('agy', 'Alpha', stamp(0), stamp(0)),
  ]
  const result = summarize({ turns, decisions: [] }, monday)
  assert.equal(result.topApp, 'Antigravity')
  assert.equal(result.topProject, 'Alpha')
  assert.equal(result.busiestDay, 'Monday')
  assert.equal(result.totalMinutes, 0)
  assert.deepEqual(summarize({ turns: turns.toReversed() }, monday), result)
})

test('recap labels use RMA App names and compact amounts', () => {
  assert.equal(appName('pi'), 'Pi Agent')
  assert.equal(appName('gemini'), 'Gemini CLI')
  assert.equal(appName('new-app'), 'New-app')
  assert.equal(appName('constructor'), 'Constructor')
  assert.deepEqual([0, 59, 60, 97, 120].map(formatDuration), ['0m', '59m', '1h', '1h 37m', '2h'])
  assert.deepEqual([1217, 10_000, 12_345, 123_456].map(formatCount), ['1,217', '10.0k', '12.3k', '123k'])
  assert.equal(weekRangeLabel({ weekStart: monday, weekEnd: addDays(monday, 6) }, 'en-US'), 'Dec 7 - Dec 13')
})
