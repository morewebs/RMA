// When a rule will next fire, from the same local calendar the daemon's
// engine reads. The pure timestamp is asserted; labels are asserted only
// where the wording is relative, so a locale's clock format stays free.

import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import test from 'node:test'
import { nextRunAt, nextRunLabel } from './next-run.js'

// A fixed local morning; every case builds its dates in the same calendar.
const now = new Date(2026, 10, 9, 9, 0, 0).getTime()
const at = (day, hour, minute) => new Date(2026, 10, day, hour, minute, 0).getTime()
const daily = (time) => ({ trigger: { kind: 'schedule', time }, created_at: now })
const interval = (minutes, lastRun, createdAt = now) => ({
  trigger: { kind: 'schedule', every_minutes: minutes },
  last_run: lastRun,
  created_at: createdAt,
})

test('a daily rule points at its next time, today or tomorrow', () => {
  assert.equal(nextRunAt(daily('10:00'), now), at(9, 10, 0))
  assert.equal(nextRunAt(daily('08:00'), now), at(10, 8, 0))
  // Exactly now has just fired; the next one is tomorrow, not today.
  assert.equal(nextRunAt(daily('09:00'), now), at(10, 9, 0))
})

test('a rule on chosen days points at the next of them', () => {
  // 9 November 2026 is a Monday.
  const on = (cron) => ({ trigger: { kind: 'schedule', cron }, created_at: now })
  assert.equal(nextRunAt(on('0 18 * * 1-5'), now), at(9, 18, 0))
  assert.equal(nextRunAt(on('0 8 * * 1-5'), now), at(10, 8, 0))
  // This Monday's has just been, so it is a week away.
  assert.equal(nextRunAt(on('0 9 * * 1'), now), at(16, 9, 0))
  assert.equal(nextRunAt(on('30 9 * * 0,6'), now), at(14, 9, 30))
  // From a Friday evening a weekday rule waits for Monday.
  assert.equal(nextRunAt(on('0 18 * * 1-5'), at(13, 19, 0)), at(16, 18, 0))
  assert.equal(nextRunAt(on('0 9 1 * *'), now), null)
})

// The zone is read when a Date is made, so each case runs in its own process.
function inZone(zone, cron, from) {
  const code = `import { nextRunAt } from ${JSON.stringify(new URL('./next-run.js', import.meta.url).href)}
    console.log(nextRunAt({ trigger: { kind: 'schedule', cron: ${JSON.stringify(cron)} } }, Date.parse(${JSON.stringify(from)})))`
  const out = execFileSync(process.execPath, ['--input-type=module', '-e', code], { env: { ...process.env, TZ: zone }, encoding: 'utf8' })
  return new Date(Number(out)).toISOString()
}

test('the next run is on the clock of the place, through both clock changes', () => {
  assert.equal(inZone('Asia/Tokyo', '0 9 * * 1', '2026-11-08T12:00:00Z'), '2026-11-09T00:00:00.000Z')
  assert.equal(inZone('Europe/Paris', '0 9 * * 1', '2026-11-08T12:00:00Z'), '2026-11-09T08:00:00.000Z')
  // 18:00 stays 18:00 when the offset moves.
  assert.equal(inZone('Europe/Paris', '0 18 * * 1-5', '2026-03-27T18:00:00Z'), '2026-03-30T16:00:00.000Z')
  // 02:30 does not come on 29 March, so it is the first moment after the gap.
  assert.equal(inZone('Europe/Paris', '30 2 * * 0', '2026-03-28T12:00:00Z'), '2026-03-29T01:00:00.000Z')
  // It comes twice on 25 October: the first of the two.
  assert.equal(inZone('Europe/Paris', '30 2 * * 0', '2026-10-24T12:00:00Z'), '2026-10-25T00:30:00.000Z')
})

test('an interval points one cadence after the run it last recorded', () => {
  assert.equal(nextRunAt(interval(30, now - 10 * 60_000), now), now + 20 * 60_000)
  // No run yet: the cadence counts from creation, not from zero.
  assert.equal(nextRunAt(interval(30, null, now - 10 * 60_000), now), now + 20 * 60_000)
  // Overdue is still a real time: the clock fires within one tick.
  assert.equal(nextRunAt(interval(30, now - 40 * 60_000), now), now - 10 * 60_000)
})

test('a webhook and an unreadable schedule have no next run', () => {
  assert.equal(nextRunAt({ trigger: { kind: 'webhook' } }, now), null)
  assert.equal(nextRunAt(daily('9am'), now), null)
  assert.equal(nextRunAt({ trigger: { kind: 'schedule' } }, now), null)
  assert.equal(nextRunAt({}, now), null)
  assert.equal(nextRunAt(interval(0, now), now), null)
  assert.equal(nextRunAt(interval('nope', now), now), null)
})

test('the label is relative while it is near, and names the clock otherwise', () => {
  assert.equal(nextRunLabel(interval(30, now - 10 * 60_000), now), 'next in 20 min')
  assert.equal(nextRunLabel(interval(30, now - 40 * 60_000), now), 'due now')
  assert.match(nextRunLabel(daily('10:00'), now), /^next /)
  assert.equal(nextRunLabel({ trigger: { kind: 'webhook' } }, now), null)
  // A rule that is off will not fire, whatever its clock says.
  assert.equal(nextRunAt({ ...daily('10:00'), enabled: false }, now), null)
})
