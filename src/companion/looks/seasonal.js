// What "Auto" wears, by the local calendar. The seasonal and Easter rules are
// adapted from MIT-licensed code, see THIRD-PARTY_NOTICES.md.

const DAY_MS = 86_400_000

/** Easter Sunday of `year` (Meeus/Jones/Butcher), as [month 1-12, day]. */
export function easterDate(year) {
  const a = year % 19
  const b = Math.floor(year / 100)
  const c = year % 100
  const d = Math.floor(b / 4)
  const e = b % 4
  const f = Math.floor((b + 8) / 25)
  const g = Math.floor((b - f + 1) / 3)
  const h = (19 * a + b - d - g + 15) % 30
  const i = Math.floor(c / 4)
  const k = c % 4
  const l = (32 + 2 * e + 2 * i - h - k) % 7
  const m = Math.floor((a + 11 * h + 22 * l) / 451)
  return [Math.floor((h + l - 7 * m + 114) / 31), ((h + l - 7 * m + 114) % 31) + 1]
}

/** A built-in look's id, or null. The first season that matches wins. */
export function seasonalLook(date) {
  const day = date.getDate()
  const month = date.getMonth() + 1
  const year = date.getFullYear()
  if ((month === 12 && day === 31) || (month === 1 && day <= 2)) return 'new-year-hat'
  if (month === 12 && day <= 26) return 'winter-hat'
  if (month === 10 || (month === 11 && day === 1)) return 'pointed-hat'
  // Two days before Easter to the day after, counted in UTC so a clock change
  // in between cannot shift the count.
  const [em, ed] = easterDate(year)
  const delta = Math.round((Date.UTC(year, month - 1, day) - Date.UTC(year, em - 1, ed)) / DAY_MS)
  if (delta >= -2 && delta <= 1) return 'rabbit-ears'
  if ((month === 6 && day >= 21) || month === 7 || month === 8) return 'shades'
  return null
}

/** The season's look, worked out once a day: it is asked often. */
export function createSeasonCache() {
  let key = ''
  let value = null
  return (date = new Date()) => {
    const day = `${date.getFullYear()}-${date.getMonth()}-${date.getDate()}`
    if (day !== key) {
      key = day
      value = seasonalLook(date)
    }
    return value
  }
}
