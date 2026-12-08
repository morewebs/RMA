import assert from 'node:assert/strict'
import test from 'node:test'
import { AUTO_SCHEDULE, WEEK_ORDER, WEEKDAYS, hasCronInput, parseBotSchedule, summarizeBotSchedule, writeBotSchedule } from './bot-schedule.js'

test('Auto delegates schedule timing and is distinct from older Off schedules', () => {
  assert.deepEqual(parseBotSchedule(AUTO_SCHEDULE), { mode: 'auto' })
  assert.deepEqual(parseBotSchedule(null), { mode: 'off' })
  assert.equal(summarizeBotSchedule(parseBotSchedule(AUTO_SCHEDULE)), 'Auto')
})

test('daily, weekdays and chosen days round-trip in the stored five-field format', () => {
  for (const [time, days, cron] of [
    ['00:05', WEEK_ORDER, '5 0 * * *'],
    ['08:00', WEEKDAYS, '0 8 * * 1-5'],
    ['23:40', [2, 4, 0], '40 23 * * 0,2,4'],
    ['09:00', [1], '0 9 * * 1'],
  ]) {
    assert.equal(writeBotSchedule(time, days), cron)
    assert.deepEqual(parseBotSchedule(cron), { mode: 'fixed', custom: false, time, days })
  }
  assert.match(summarizeBotSchedule(parseBotSchedule('40 23 * * 0,2,4')), /^Tue, Thu, Sun at /)
  assert.match(summarizeBotSchedule(parseBotSchedule('0 8 * * 1-5')), /^Weekdays at /)
})

test('a schedule outside the simple controls stays custom', () => {
  for (const cron of ['30 */3 * * 1-5', '0 8 1 * *', '0 8 * * MON-FRI', '@weekly', '65 25 * * *']) {
    assert.deepEqual(parseBotSchedule(cron), { mode: 'fixed', custom: true })
  }
})

test('custom input accepts five fields or a cron alias, but not an empty draft', () => {
  assert.equal(hasCronInput('30 */3 * * 1-5'), true)
  assert.equal(hasCronInput('@weekly'), true)
  assert.equal(hasCronInput(''), false)
  assert.equal(hasCronInput('* *'), false)
})
