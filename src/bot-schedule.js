// The stored schedule has three policies: @auto delegates timing to the bot,
// null disables the job, and a cron expression sets a fixed schedule.
export const AUTO_SCHEDULE = '@auto'
export const DEFAULT_FIXED_SCHEDULE = '0 9 * * *'
export const SCHEDULE_DAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday']
export const WEEK_ORDER = [1, 2, 3, 4, 5, 6, 0]
export const WEEKDAYS = WEEK_ORDER.slice(0, 5)
const wallClock = new Intl.DateTimeFormat(undefined, { hour: 'numeric', minute: '2-digit', timeZone: 'UTC' })

export function parseBotSchedule(value) {
  const cron = value?.trim()
  if (cron === AUTO_SCHEDULE) return { mode: 'auto' }
  if (cron == null) return { mode: 'off' }
  const match = /^(\d{1,2})\s+(\d{1,2})\s+\*\s+\*\s+(\*|1-5|[0-6](?:,[0-6])*)$/.exec(cron)
  if (!match || Number(match[1]) > 59 || Number(match[2]) > 23) return { mode: 'fixed', custom: true }
  const [, minute, hour, weekday] = match
  const time = `${hour.padStart(2, '0')}:${minute.padStart(2, '0')}`
  const listedDays = weekday.split(',').map(Number)
  const days = weekday === '*' ? WEEK_ORDER : weekday === '1-5' ? WEEKDAYS
    : WEEK_ORDER.filter((day) => listedDays.includes(day))
  return { mode: 'fixed', custom: false, time, days }
}

export function writeBotSchedule(time, days) {
  const [hour, minute] = time.split(':').map(Number)
  const weekday = days.length === 7 ? '*' : isWeekdays(days) ? '1-5' : days.toSorted((a, b) => a - b).join(',')
  return `${minute} ${hour} * * ${weekday}`
}

const isWeekdays = (days) => days.length === 5 && WEEKDAYS.every((day) => days.includes(day))

export function summarizeBotSchedule({ mode, custom, time, days }) {
  if (mode === 'auto') return 'Auto'
  if (mode === 'off') return 'Off'
  if (custom) return 'Custom cron'
  const recurrence = days.length === 7 ? 'Every day' : isWeekdays(days) ? 'Weekdays'
    : WEEK_ORDER.filter((day) => days.includes(day)).map((day) => SCHEDULE_DAYS[day].slice(0, 3)).join(', ')
  const [hour, minute] = time.split(':').map(Number)
  // Cron stores a wall-clock time, not an instant to convert to a time zone.
  return `${recurrence} at ${wallClock.format(new Date(Date.UTC(2000, 0, 1, hour, minute)))}`
}

// Check the input's shape without guessing which scheduler extensions a bot
// will ultimately support. Existing arbitrary expressions still round-trip.
export function hasCronInput(value) {
  const cron = value.trim()
  return /^@(yearly|annually|monthly|weekly|daily|midnight|hourly|reboot)$/i.test(cron) ||
    cron.split(/\s+/).length === 5
}
