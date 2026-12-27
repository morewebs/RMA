// Reads a sentence such as "Every weekday at 6pm check failing tests in
// website" into the draft of a rule: when it runs, on which App and machine,
// and the task with none of those words left in it.
//
// It knows word shapes, not language. So whatever it recognizes and a rule
// cannot do ("on the last Friday of the month", "until March", "UTC") is said
// in `notes`, and the field it would have filled stays empty: the person picks
// it in the form. Nothing here fills in a time or a day the sentence did not
// give. A note states a fact about the sentence, so it stays true while the
// person fills the form in.

import { WEEK_ORDER, WEEKDAYS, SCHEDULE_DAYS } from './bot-schedule.js'
import { harnessLabel } from './harness-names.js'
import { titleFrom } from './state/reducer.js'

const APP_WORDS = [
  ['claude code', 'claude'], ['claude', 'claude'], ['codex', 'codex'], ['opencode', 'opencode'],
  ['pi', 'pi'], ['grok', 'grok'], ['antigravity', 'agy'], ['agy', 'agy'],
  ['muse code', 'muse'], ['muse', 'muse'],
]
const NUMBERS = {
  one: 1, two: 2, three: 3, four: 4, five: 5, six: 6, seven: 7, eight: 8, nine: 9, ten: 10,
  eleven: 11, twelve: 12, fifteen: 15, twenty: 20, thirty: 30, 'forty-five': 45, sixty: 60, ninety: 90,
}
const MONTHS = ['jan', 'feb', 'mar', 'apr', 'may', 'jun', 'jul', 'aug', 'sep', 'oct', 'nov', 'dec']
const WEEKEND = [6, 0]
/// The longest interval the daemon keeps, in minutes.
const LONGEST_INTERVAL = 1440
/// How many words from the end a schedule can start.
const TAIL_WORDS = 24

// ---- the words ----

const END = String.raw`(?![\w'\u2019-])`
const NUM = String.raw`(?:\d+(?:\.\d+)?|${Object.keys(NUMBERS).join('|')})`
const DAY = String.raw`(?:mon(?:day)?|tue(?:s(?:day)?)?|wed(?:s|nesday)?|thu(?:rs?(?:day)?)?|fri(?:day)?|sat(?:urday)?|sun(?:day)?)s?`
const FULL_DAY = String.raw`(?:mon|tues|wednes|thurs|fri|satur|sun)day`
const JOIN = String.raw`(?:\s*,\s*(?:and\s+|or\s+)?|\s+and\s+|\s+or\s+|\s*[&/+]\s*)`
const DAYS = String.raw`${DAY}(?:${JOIN}(?:(?:every|each|on)\s+)?${DAY}${END})*`
const PART = String.raw`(?:mornings?|afternoons?|evenings?|nights?)`
const MONTH = String.raw`(?:jan(?:uary)?|feb(?:ruary)?|mar(?:ch)?|apr(?:il)?|may|june?|july?|aug(?:ust)?|sept?(?:ember)?|oct(?:ober)?|nov(?:ember)?|dec(?:ember)?)`
const NTH_DAY = String.raw`\d{1,2}(?:st|nd|rd|th)`
const NTH = String.raw`(?:first|second|third|fourth|fifth|last|final|${NTH_DAY})`
const DATE = String.raw`(?:\d{4}-\d{2}-\d{2}|${MONTH}(?:\s+\d{1,2}(?:st|nd|rd|th)?)?|\d{1,2}(?:st|nd|rd|th)?\s+(?:of\s+)?${MONTH})(?:,?\s+\d{4})?`
const CLOCK = String.raw`(?:\d{1,2}(?:[:.]\d{2})?\s*[ap]\.?m(?:\.|\b)|\d{1,2}[:.h]\d{2}|noon|midday|midnight)`
const LOOSE_CLOCK = String.raw`(?:${CLOCK}|\d{1,2})`
const SPOKEN_CLOCK = String.raw`(?:half|quarter|${NUM})\s+(?:past|to)\s+(?:\d{1,2}|noon|midnight)`
const PERIOD = String.raw`(?:day|week|month|quarter|year|sprint)`
const DAY_WORD = String.raw`(?:${DAY}|days?|weekdays?|(?:working|business|work)\s?days?|weekends?|weeks?)`

const at = (source, flags = 'iy') => new RegExp(source, flags)

function dayNumber(word) {
  const start = word.trim().toLowerCase().slice(0, 3)
  return SCHEDULE_DAYS.findIndex((day) => day.toLowerCase().startsWith(start))
}
const dayNumbers = (text) => [...text.matchAll(new RegExp(String.raw`\b${DAY}${END}`, 'gi'))].map(([word]) => dayNumber(word))
const inWeekOrder = (days) => WEEK_ORDER.filter((day) => days.includes(day))
const numberOf = (word) => NUMBERS[word.toLowerCase()] ?? Number(word)

/// The time a clock word names, or null: an impossible one, or an hour that
/// could be of the morning or the evening and has no word that says which.
function clockTime(word, part = null) {
  const text = word.trim().toLowerCase()
  if (text === 'noon' || text === 'midday') return '12:00'
  if (text === 'midnight') return '00:00'
  const spoken = /^(\S+)\s+(past|to)\s+(\S+)$/.exec(text)
  if (spoken) {
    // "Quarter to 6" is as open as "6" about the half of the day.
    const hour = clockTime(spoken[3], part)
    const minutes = { half: 30, quarter: 15 }[spoken[1]] ?? numberOf(spoken[1])
    if (!hour || !(minutes < 60)) return null
    const total = (Number(hour.slice(0, 2)) * 60 + (spoken[2] === 'to' ? -minutes : minutes) + 1440) % 1440
    return `${String(Math.floor(total / 60)).padStart(2, '0')}:${String(total % 60).padStart(2, '0')}`
  }
  const match = /^(\d{1,2})(?:[:.h](\d{2}))?\s*(?:([ap])\.?m\.?)?$/.exec(text)
  if (!match) return null
  let hour = Number(match[1])
  const minute = Number(match[2] ?? 0)
  if (minute > 59 || hour > 23) return null
  if (match[3]) {
    if (hour < 1 || hour > 12) return null
    hour = (hour % 12) + (match[3] === 'p' ? 12 : 0)
  } else if (hour <= 12 && (part || match[2] == null)) {
    // "at 6": only a part of the day settles it. A night begins before
    // midnight and goes on after it.
    if (!part) return null
    if (/^night/.test(part)) {
      if (hour === 12) hour = 0
      else if (hour >= 6) hour += 12
    } else if (/^(afternoon|evening)/.test(part)) hour = (hour % 12) + 12
    else if (hour === 12) return null // no hour of a morning
  }
  return `${String(hour).padStart(2, '0')}:${String(minute).padStart(2, '0')}`
}

// ---- one stretch of schedule words ----

const blank = () => ({
  days: null, weekly: false, every: null, once: null, time: null, part: null, clock: null,
  times: 0, refused: [], limits: [], zone: null, app: null, machine: null, project: null, words: 0, adjective: false,
})

const recurring = (s) => s.days !== null || s.weekly
const says = (s) => recurring(s) || s.every !== null || s.once !== null || s.refused.length > 0
/// Two answers to one question: "every 30 minutes on weekdays", "at 9am and 5pm".
const clashes = (s) => s.times > 1 || (s.every !== null && (recurring(s) || s.times > 0 || s.once !== null))
  || (s.once !== null && (s.days !== null || s.weekly) && s.once.day == null)

function addDays(s, days) {
  s.days = inWeekOrder([...(s.days ?? []), ...days])
}
function addClock(s, word, part) {
  s.times += 1
  s.clock = word.trim()
  if (part) s.part = part.toLowerCase()
}

// Tried in this order at each place, so a phrase a rule cannot follow is read
// whole before a shorter one inside it is taken for something it can.
const UNITS = [
  // Not possible: which week of the month, every other week, months and years.
  [String.raw`(?:(?:on|every|each)\s+)+(?:the\s+)?${NTH}(?:${JOIN}(?:the\s+)?${NTH})*\s+${DAY_WORD}(?:\s+(?:of|in)\s+(?:(?:the|each|every|a)\s+)?(?:${PERIOD}|${MONTH}))?${END}`, (s, m) => s.refused.push(m[0])],
  [String.raw`(?:(?:on|every|each)\s+)*(?:the\s+)?${NTH}(?:${JOIN}(?:the\s+)?${NTH})*(?:\s+${DAY_WORD})?\s+(?:of|in)\s+(?:the|each|every|a)\s+${PERIOD}${END}`, (s, m) => s.refused.push(m[0])],
  [String.raw`(?:on|every|each)\s+(?:the\s+)?${NTH_DAY}${END}(?!\s+(?:of\s+)?${MONTH})`, (s, m) => s.refused.push(m[0])],
  [String.raw`(?:at|by|on)\s+(?:the\s+)?(?:end|start|beginning)\s+of\s+(?:(?:the|each|every)\s+)?(?:${PERIOD}|month)${END}`, (s, m) => s.refused.push(m[0])],
  [String.raw`(?:every|each)\s+other\s+hour${END}`, (s) => { s.every = 120 }],
  [String.raw`(?:every|each)\s+(?:other|second|third|alternate|2nd|3rd)\s+(?:${DAY_WORD}|months?|quarters?|years?)${END}`, (s, m) => s.refused.push(m[0])],
  [String.raw`(?:every|each)\s+(?:few|couple\s+of|several)\s+\w+${END}`, (s, m) => s.refused.push(m[0])],
  [String.raw`(?:every|each)\s+(?:month|quarter|year|fortnight|second|${MONTH}(?:\s+\d{1,2}(?:st|nd|rd|th)?)?)${END}`, (s, m) => s.refused.push(m[0])],
  [String.raw`(?:every|each)\s+(${NUM})\s+(?:seconds?|secs?|(?:business\s+|working\s+)?days?|weeks?|months?|quarters?|years?)${END}`,
    (s, m) => (numberOf(m[1]) === 1 && /days?$/i.test(m[0]) ? addDays(s, WEEK_ORDER) : s.refused.push(m[0]))],
  [String.raw`(?:monthly|quarterly|yearly|annually|fortnightly|bi-?weekly|bi-?monthly)${END}`, (s, m) => { s.refused.push(m[0]); s.adjective = true }],
  [String.raw`(?:(?:twice|${NUM}\s+times)\s+(?:a|an|per|every|each)\s+\w+|once\s+(?:a|per|every|each)\s+(?:month|quarter|year))${END}`, (s, m) => s.refused.push(m[0])],
  // Not possible: a window, a start, an end, an exception that is not a day.
  [String.raw`(?:between|from)\s+${LOOSE_CLOCK}\s*(?:and|to|until|till|-|\u2013)\s*${LOOSE_CLOCK}${END}`, (s, m) => s.limits.push(m[0])],
  [String.raw`(?:during|in|within|outside)\s+(?:business|working|office|work)\s+hours${END}`, (s, m) => s.limits.push(m[0])],
  [String.raw`(?:starting|beginning|from)\s+(?:(?:on|from|at|next)\s+)*(?:${FULL_DAY}(?!\s*(?:to|through|thru|until|till|-|\u2013)\s*${DAY})|today|tomorrow|now|week|month|${DATE}|${CLOCK})${END}`, (s, m) => s.limits.push(m[0])],
  [String.raw`(?:until|till|through)\s+(?:(?:the\s+)?end\s+of\s+(?:(?:the|this|next)\s+)?\w+|(?:next\s+)?(?:${DAY}|${PERIOD})|tomorrow|further\s+notice|${DATE})${END}`, (s, m) => s.limits.push(m[0])],
  [String.raw`for\s+(?:the\s+next\s+)?${NUM}\s+(?:days?|weeks?|months?|hours?|times)${END}`, (s, m) => s.limits.push(m[0])],
  [String.raw`(?:except|excluding|but\s+not|apart\s+from|other\s+than|not)\s+(?:(?:on|for)\s+)?(?:(?:the\s+)?(weekends?)|(${DAYS}))${END}`, (s, m) => {
    const out = m[1] ? WEEKEND : dayNumbers(m[2])
    if (s.days === null) s.limits.push(m[0])
    else s.days = s.days.filter((day) => !out.includes(day))
  }],
  [String.raw`(?:except|excluding|but\s+not|apart\s+from)\s+(?:(?:on|for)\s+)?(?:(?:public|bank|national)\s+)?holidays${END}`, (s, m) => s.limits.push(m[0])],
  // An interval.
  [String.raw`(?:every|each)\s+hour\s+and\s+a\s+half${END}`, (s) => { s.every = 90 }],
  [String.raw`(?:every|each)\s+(?:half\s+(?:an\s+)?hour|half-hour)${END}`, (s) => { s.every = 30 }],
  [String.raw`(?:every|each)\s+quarter\s+(?:of\s+an\s+)?hour${END}`, (s) => { s.every = 15 }],
  [String.raw`(?:every|each)\s+(?:(${NUM})\s*)?(minutes?|mins?|hours?|hrs?)${END}`, (s, m) => {
    const minutes = (m[1] ? numberOf(m[1]) : 1) * (/^h/i.test(m[2]) ? 60 : 1)
    if (Number.isInteger(minutes) && minutes >= 1 && minutes <= LONGEST_INTERVAL) s.every = minutes
    else s.refused.push(m[0])
  }],
  [String.raw`(?:hourly|once\s+(?:an|per|every)\s+hour)${END}`, (s, m) => { s.every = 60; s.adjective = /^hourly/i.test(m[0]) }],
  // Days that come back.
  [String.raw`(?:every\s*(?:single\s+)?day|each\s+day|once\s+(?:a|per)\s+day|days)${END}(?!\s+of\b)`, (s, m) => (/^days$/i.test(m[0]) ? false : addDays(s, WEEK_ORDER))],
  [String.raw`(?:every|each)\s+(${PART}|noon|midday|midnight)${END}`, (s, m) => {
    addDays(s, WEEK_ORDER)
    if (/^(noon|mid)/i.test(m[1])) addClock(s, m[1])
    else s.part = m[1].toLowerCase()
  }],
  [String.raw`(daily|nightly)${END}`, (s, m) => { addDays(s, WEEK_ORDER); s.adjective = true; if (/^n/i.test(m[1])) s.part ??= 'night' }],
  [String.raw`(?:(?:(?:on|every|each)\s+)+(?:weekday|(?:working|business|work)\s?day)s?|weekdays|(?:working|business|work)\s?days)(?:\s+(${PART}))?${END}`, (s, m) => {
    addDays(s, WEEKDAYS)
    if (m[1]) s.part = m[1].toLowerCase()
  }],
  [String.raw`(?:(?:every|each|on|at|over)\s+)+(?:the\s+)?weekends?${END}|weekends${END}`, (s) => addDays(s, WEEKEND)],
  [String.raw`(?:(?:every|each|on|from)\s+)*(${DAY})\s*(?:-|\u2013|to|through|thru|until|till)\s*(${DAY})(?:\s+(${PART}))?${END}`, (s, m) => {
    const [first, last] = [dayNumber(m[1]), dayNumber(m[2])]
    const days = []
    for (let day = first; ; day = (day + 1) % 7) {
      days.push(day)
      if (day === last) break
    }
    addDays(s, days)
    if (m[3]) s.part = m[3].toLowerCase()
  }],
  [String.raw`(?:weekly|every\s+week|each\s+week|once\s+(?:a|per)\s+week)${END}(?:\s+on(?=\s+${DAY}))?`, (s, m) => { s.weekly = true; s.adjective = /^weekly/i.test(m[0]) }],
  [String.raw`(?:every|each)\s+(${DAYS})(?:\s+(${PART}))?${END}`, (s, m) => { addDays(s, dayNumbers(m[1])); if (m[2]) s.part = m[2].toLowerCase() }],
  // "On Monday" is one Monday; "on Mondays" and "on Monday and Friday" are not.
  [String.raw`(?:(on|this|next|this\s+coming|on\s+the\s+next)\s+)?(${DAYS})(?:\s+(${PART}))?${END}`, (s, m, rest) => {
    const days = dayNumbers(m[2])
    const many = days.length > 1 || /days$/i.test(m[2])
    // A day's name on its own can start a task: "Monday notes", "sun chart".
    if (!m[1]) {
      const timed = at(String.raw`[\s,]+(?:at\b|${CLOCK})`).test(rest)
      const whole = /days?$/i.test(m[2])
      if (!(s.days !== null && timed) && !(whole && (many || s.weekly || timed))) return false
    }
    if (m[3]) s.part = m[3].toLowerCase()
    if (many || s.weekly || s.days !== null) return addDays(s, days)
    s.once = { day: days[0], next: /next/i.test(m[1] ?? ''), words: m[0] }
  }],
  // One day.
  [String.raw`(?:once|one\s+time|just\s+once)\s+(?=(?:on|at|today|tonight|tomorrow|this|next|in|${DATE})\b)`, () => {}],
  [String.raw`(today|tonight|tomorrow)(?:\s+(${PART}))?${END}`, (s, m) => {
    s.once = { ahead: /^tom/i.test(m[1]) ? 1 : 0, words: m[0] }
    const part = m[2] ?? (/^tonight/i.test(m[1]) ? 'night' : null)
    if (part) s.part = part.toLowerCase()
  }],
  [String.raw`in\s+(${NUM}|an?)\s+(minutes?|mins?|hours?|hrs?)${END}`, (s, m) => {
    s.once = { after: (/^an?$/i.test(m[1]) ? 1 : numberOf(m[1])) * (/^h/i.test(m[2]) ? 60 : 1), words: m[0] }
  }],
  [String.raw`(?:on\s+)?(?:the\s+)?(?:(\d{4})-(\d{2})-(\d{2})|(${MONTH})\s+(\d{1,2})(?:st|nd|rd|th)?|(\d{1,2})(?:st|nd|rd|th)?\s+(?:of\s+)?(${MONTH}))(?:,?\s+(\d{4}))?${END}`, (s, m) => {
    const month = m[2] ? Number(m[2]) - 1 : MONTHS.indexOf((m[4] ?? m[7]).slice(0, 3).toLowerCase())
    const year = m[1] ?? m[8]
    s.once = { month, date: Number(m[3] ?? m[5] ?? m[6]), year: year ? Number(year) : null, words: m[0] }
  }],
  // The time.
  [String.raw`(?:(?:at|around|about|@)\s*)?${CLOCK}(?:${JOIN}(?:at\s+)?${LOOSE_CLOCK}${END})+`, (s, m) => { s.times += 2; s.clock = m[0] }],
  [String.raw`at\s+\d{1,2}(?:${JOIN}(?:at\s+)?${LOOSE_CLOCK}${END})+`, (s, m) => { s.times += 2; s.clock = m[0] }],
  [String.raw`(?:before|after|by)\s+${CLOCK}`, (s, m) => s.limits.push(m[0])],
  [String.raw`(?:at\s+)?(?:sunrise|sunset|dawn|dusk|lunch(?:time)?|end\s+of\s+day|eod)${END}`, (s, m) => s.limits.push(m[0])],
  [String.raw`(?:(?:at|around|about)\s+)?(${SPOKEN_CLOCK})(?:\s+(?:in\s+the|at)\s+(${PART}))?${END}`, (s, m) => addClock(s, m[1], m[2])],
  [String.raw`(?:(?:at|around|about|@)\s*)?(${CLOCK})(?:\s*(?:sharp|o'?clock))?(?:\s+(?:in\s+the|at)\s+(${PART}))?(?![\w'\u2019])`, (s, m) => addClock(s, m[1], m[2])],
  [String.raw`(?:at|around|about|@)\s*(\d{2})(\d{2})(?:\s*(?:hours|hrs|h))?${END}`, (s, m) => addClock(s, `${m[1]}:${m[2]}`)],
  [String.raw`(?:at|around|about|@)\s*(\d{1,2})(?:\s*(?:h|o'?clock))?(?:\s+(?:in\s+the|at)\s+(${PART}))?${END}(?![.:]\d)`, (s, m) => addClock(s, m[1], m[2])],
]
UNITS.forEach((unit) => { unit[0] = at(unit[0]) })

// A time zone is read in capitals: "est" and "pt" are words too.
const ZONE = at(String.raw`(?:in\s+)?((?:UTC|GMT|EST|EDT|CST|CDT|MST|MDT|PST|PDT|ET|CT|MT|PT|BST|WET|WEST|CET|CEST|EET|EEST|MSK|IST|JST|KST|SGT|AEST|AEDT|NZST|NZDT)(?:\s*[+-]\s*\d{1,2}(?::?\d{2})?)?|[A-Z][a-z]+(?:\s[A-Z][a-z]+)?\s+time)(?![\w'\u2019-])`, 'y')
const OWN_CLOCK = at(String.raw`(?:(?:my|our|local)\s+(?:local\s+)?time)${END}`)
const GAP = at(String.raw`(?:\s*,\s*(?:and\s+)?|\s+and\s+(?=(?:every|each|on|at|again)\b|${DAY}\s+(?:at\b|\d))|\s+)`)

const escaped = (name) => String(name).replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
/// A name of the user's, whole: an edge that is a letter ends where a word does.
const wholeName = (name) => `${/^\w/.test(name) ? '\\b' : ''}${escaped(name)}${/\w$/.test(name) ? '\\b' : ''}`

/// Reads as many schedule words as follow each other from `from`. Returns what
/// they said and where they end; `end` is `from` when there are none.
function readFrom(text, from, routes) {
  const s = blank()
  let end = from
  let next = from
  for (;;) {
    const had = end
    if (s.clock && s.times === 1) {
      OWN_CLOCK.lastIndex = next
      ZONE.lastIndex = next
      const own = OWN_CLOCK.exec(text)
      const zone = own ? null : ZONE.exec(text)
      if (zone) s.zone = zone[1]
      if (own || zone) end = next + (own ?? zone)[0].length
    }
    for (const [words, take] of end > had ? [] : UNITS) {
      words.lastIndex = next
      const match = words.exec(text)
      if (!match) continue
      const wasAdjective = s.adjective
      s.adjective = false
      if (take(s, match, text.slice(next + match[0].length)) === false) {
        s.adjective = wasAdjective
        continue
      }
      s.words += 1
      s.adjective = s.adjective && s.words === 1
      end = next + match[0].trimEnd().length
      break
    }
    // "with Codex", "on build-box" and "in website" beside a schedule say
    // where it runs.
    for (const { words, key, value } of end > had || from === end ? [] : routes) {
      words.lastIndex = next
      const match = words.exec(text)
      if (!match) continue
      s[key] = value
      end = next + match[0].length
      break
    }
    if (end === had) break
    GAP.lastIndex = end
    const gap = GAP.exec(text)
    if (!gap) break
    next = end + gap[0].length
  }
  return { ...s, from, end, text: text.slice(from, end) }
}

const wordStarts = (text) => [...text.matchAll(/(?<![\w'\u2019-])[\w@]/g)].map((match) => match.index)

/// The schedule words at the very end: the longest stretch that agrees with
/// itself, so "what changed today every weekday at 6pm" starts at "every".
function readTail(text, routes, wanted) {
  const stop = text.replace(/[\s.!?,;]+$/, '').length
  for (const from of wordStarts(text).slice(-TAIL_WORDS)) {
    const s = readFrom(text, from, routes)
    if (s.end >= stop && wanted(s) && !(s.once && recurring(s) && !s.weekly)) return s
  }
  return null
}

function readMiddle(text, routes, wanted) {
  for (const from of wordStarts(text)) {
    const s = readFrom(text, from, routes)
    if (s.end > from && wanted(s)) return s
  }
  return null
}

const cut = (text, part) => `${text.slice(0, part.from).trimEnd()} ${text.slice(part.end).trimStart()}`.trim()

// ---- what starts it that is not a clock ----

const HOOK = String.raw`(?:when(?:ever)?|if|once|after|on|every\s+time|each\s+time)\s+(?:(?:a|an|the|my|any|this)\s+)?(?:[\w-]+\s+){0,3}?web\s?hook\b(?:\s+(?:arrives?|fires?|comes?\s+in|is\s+\w+|gets?\s+\w+|hits?|calls?|lands?|triggers?|runs?))?`
const HOOK_FIRST = new RegExp(String.raw`^${HOOK}\s*[,:]?\s*(?:then\s+)?`, 'i')
const HOOK_LAST = new RegExp(String.raw`[\s,]+${HOOK}[\s.!]*$`, 'i')
const EVENT = String.raw`(?:when(?:ever)?|if|as\s+soon\s+as|after|once|every\s+time|each\s+time|on\s+(?:every|each|any|a|new)(?:\s+new)?\s+(?:push|commit|pull\s+request|pr|issue|release|tag|merge|deploy(?:ment)?|comment|review)(?:es|s)?)\b`
const EVENT_FIRST = new RegExp(String.raw`^${EVENT}[^,]*?(?=,|\s+then\s|\s+(?:open|start)\s+an?\s+(?:new\s+)?chat\b)`, 'i')
const EVENT_WHOLE = new RegExp(String.raw`^${EVENT}`, 'i')
const EVENT_LAST = /\s(?:when(?:ever)?|as\s+soon\s+as|every\s+time|each\s+time)\s+[^,]+$/i

// ---- the task ----

const LEAD = /^(?:please\s+)?(?:(?:make|create|add|set\s+up|new|schedule)\s+(?:me\s+)?(?:an?\s+)?(?:new\s+)?(?:rule|automation|job|schedule|routine|reminder)\b\s*(?:(?:that|which|to|for|where)\b)?\s*[:,-]?\s*)/i
const OPEN_CHAT = /^(?:open|start)\s+(?:an?\s+)?(?:new\s+)?chat\b.*?\b(?:to|that|which)\b\s*(.+)$/is

function taskOf(text) {
  let task = text.trim().replace(/^[\s,;:.-]+/, '').replace(/^(?:(?:and\s+)?then|please|to)\s+/i, '')
  task = OPEN_CHAT.exec(task)?.[1] ?? task
  return task.replace(/[\s,;:]+$/, '').replace(/[.!?]+$/, '').trim()
}

const named = (text) => (text ? text[0].toUpperCase() + text.slice(1) : '')
const quoted = (text) => `“${text.trim()}”`
const cannotRun = (words) => `A rule cannot run ${words}. It can run on days of the week, once, or every few minutes.`
const cannotStart = (words) => `A rule cannot start ${quoted(words)}. It starts on a schedule or when a webhook arrives.`

// ---- putting it together ----

/// The moment a one-time schedule names, or null when it has passed.
function onceAt(once, time, now) {
  if (once.after != null) return Math.ceil((now + once.after * 60_000) / 60_000) * 60_000
  const [hour, minute] = time.split(':').map(Number)
  const today = new Date(now)
  const on = (year, month, date) => new Date(year, month, date, hour, minute).getTime()
  if (once.ahead != null || once.day != null) {
    let ahead = once.ahead ?? (once.day - today.getDay() + 7) % 7
    const day = (days) => on(today.getFullYear(), today.getMonth(), today.getDate() + days)
    if (once.day != null && ((ahead === 0 && once.next) || day(ahead) <= now)) ahead += 7
    return day(ahead) > now ? day(ahead) : null
  }
  const year = once.year ?? today.getFullYear()
  const real = new Date(year, once.month, once.date)
  if (real.getMonth() !== once.month && !(once.month === 1 && once.date === 29)) return null
  const moment = on(year, once.month, once.date)
  if (moment > now) return moment
  return once.year == null ? on(year + 1, once.month, once.date) : null
}

/// The schedule fields the form opens with, and what has to be said about them.
function scheduleOf(s, now) {
  const notes = []
  const open = { cadence: null, time: '', days: [], onceAt: null }
  if (!says(s) && s.times === 0) {
    return { ...open, notes: ['The description does not say when the rule runs.'] }
  }
  if (clashes(s)) {
    return { ...open, notes: [`A rule has one schedule, and ${quoted(s.text)} asks for more than one.`] }
  }
  let time = s.clock ? clockTime(s.clock, s.part) : null
  if (s.zone) {
    time = null
    notes.push(`Rules use the clock of the computer they run on, not ${quoted(s.zone)}.`)
  } else if (s.clock && !time) {
    const hour = Number(/^(?:.*(?:past|to)\s+)?(\d{1,2})$/i.exec(s.clock)?.[1])
    notes.push(hour >= 1 && hour <= 12
      ? `${quoted(`at ${s.clock}`)} can be ${/^12$/.test(s.clock) ? 'noon or midnight' : 'morning or evening'}.`
      : `${quoted(s.clock)} is not a time of day.`)
  }
  if (s.limits.length) {
    notes.push(`A rule cannot follow ${s.limits.map(quoted).join(' or ')}, so this one would run without it.`)
  }
  if (s.refused.length) {
    notes.unshift(cannotRun(s.refused.map(quoted).join(' or ')))
    return { ...open, time: time ?? '', notes }
  }
  if (s.every !== null) {
    return s.limits.length
      ? { ...open, notes: [cannotRun(quoted(s.text))] }
      : { ...open, cadence: String(s.every), notes }
  }
  if (s.once) {
    if (s.once.after == null && !time) {
      if (!notes.length) notes.push(`${quoted(s.once.words)} has no time of day.`)
      return { ...open, cadence: 'once', notes }
    }
    const moment = onceAt(s.once, time, now)
    if (moment === null) notes.push(`${quoted(s.text)} is not a date and time to come.`)
    return { ...open, cadence: 'once', onceAt: moment, notes }
  }
  if (!recurring(s)) {
    notes.push('The description does not say on which days the rule runs.')
    return { ...open, time: time ?? '', notes }
  }
  const days = s.days ?? []
  if (!time && !notes.length) notes.push('The description gives no time of day.')
  if (!days.length) notes.push('The description does not say on which days of the week.')
  const cadence = days.length === 7 ? 'daily' : days.length === 5 && WEEKDAYS.every((day) => days.includes(day)) ? 'weekdays' : 'weekly'
  return { ...open, cadence, time: time ?? '', days, notes }
}

/// What two stretches of one sentence say together: "Every Monday" at its
/// start and "at 9am" at its end.
function together(first, second) {
  if (!first || !second) return first ?? second ?? { ...blank(), text: '' }
  return {
    ...first,
    days: first.days ?? second.days,
    weekly: first.weekly || second.weekly,
    every: first.every ?? second.every,
    once: first.once ?? second.once,
    clock: first.clock ?? second.clock,
    part: second.clock ? second.part ?? first.part : first.part ?? second.part,
    times: first.times + second.times,
    zone: first.zone ?? second.zone,
    refused: [...first.refused, ...second.refused],
    limits: [...first.limits, ...second.limits],
    app: first.app ?? second.app,
    machine: first.machine ?? second.machine,
    project: first.project ?? second.project,
    text: `${first.text} ${second.text}`,
  }
}

/// Finds the schedule in the sentence and takes its words out.
function findSchedule(text, routes) {
  const exact = (s) => s.clock && !s.refused.length && says(s)
  let head = readFrom(text, 0, routes)
  if (head.end === 0 || !(says(head) || head.times)) head = null
  // "Weekly report on Friday at 4pm": the first word belongs to the task when
  // the end has the whole schedule.
  if (!head || head.adjective) {
    const tail = readTail(text, routes, exact)
    if (tail) {
      if (tail.once?.day != null && /\b(?:weekly|every\s+week)\b/i.test(text.slice(0, tail.from))) {
        tail.days = [tail.once.day]
        tail.once = null
      }
      return { found: tail, rest: text.slice(0, tail.from) }
    }
  }
  let rest = head ? text.slice(head.end) : text
  let found = head
  const needsDays = () => !found || !says(found)
  const needsClock = () => !found || (found.every === null && !found.clock && found.once?.after == null)
  const look = (reader, wanted, keep = false) => {
    const more = reader(rest, routes, wanted)
    if (!more) return
    found = found ? together(found, more) : more
    if (!keep) rest = cut(rest, more)
  }
  const onlyClock = (s) => s.times > 0 && !says(s)
  const repeats = (s) => (recurring(s) || s.every !== null || s.refused.length > 0) && !s.adjective && !(found?.clock && s.clock)
  if (needsDays()) look(readTail, (s) => repeats(s) || (s.adjective && says(s)) || (Boolean(found?.clock) && s.once !== null) || s.once?.after != null)
  if (needsClock()) look(readTail, onlyClock)
  if (needsDays()) look(readMiddle, repeats)
  // "Write a weekly report": it says when, and it is part of the task too.
  if (needsDays()) look(readMiddle, (s) => s.adjective && says(s), true)
  if (needsClock() && found && says(found)) look(readMiddle, (s) => onlyClock(s) && !/^\d{1,2}$/.test(s.clock))
  return { found, rest }
}

/// The draft a sentence gives. `machines` is `{ id, name, status, this_machine }`,
/// `projects` the names a sentence can use, `apps` the ids of the Apps that can
/// run here (left out: not known). `schedule` holds the form's own fields, with
/// null or '' for what the person still has to choose, and `notes` says why.
export function readRule(sentence, { machines = [], projects = [], apps = null, defaults = {}, now = Date.now() } = {}) {
  const said = String(sentence ?? '').trim()
  const text = said.replace(LEAD, '')
  const notes = []
  const routes = [
    ...APP_WORDS.map(([word, value]) => ({ key: 'app', value, words: at(String.raw`(?:with|using|via|in)\s+${word}${END}`) })),
    ...projects.filter(Boolean).map((name) => ({ key: 'project', value: name, words: at(String.raw`(?:in|for)\s+(?:the\s+)?${wholeName(name)}`) })),
    ...machines.filter((m) => m.name).map((m) => ({ key: 'machine', value: m.id, words: at(String.raw`on\s+(?:the\s+)?${wholeName(m.name)}`) })),
  ]

  let kind = 'schedule'
  let schedule = null
  let read = readFrom(text, 0, routes)
  let rest = text
  const leads = read.end > 0 && (says(read) || read.times > 0)
  const eventFirst = leads ? null : EVENT_FIRST.exec(text) ?? (EVENT_WHOLE.test(text) ? [text] : null)
  if (!leads && HOOK_FIRST.test(text)) {
    kind = 'webhook'
    rest = text.replace(HOOK_FIRST, '')
  } else if (eventFirst) {
    notes.push(cannotStart(eventFirst[0]))
    schedule = { cadence: null, time: '', days: [], onceAt: null }
    rest = eventFirst[0] === text ? text : text.slice(eventFirst[0].length)
  } else {
    const { found, rest: left } = findSchedule(text, routes)
    if (!found && HOOK_LAST.test(text)) {
      kind = 'webhook'
      rest = text.replace(HOOK_LAST, '')
    } else {
      const event = found ? null : EVENT_LAST.exec(text)
      if (event) {
        notes.push(cannotStart(event[0]))
        schedule = { cadence: null, time: '', days: [], onceAt: null }
      } else {
        const { notes: more, ...fields } = scheduleOf(together(found, null), now)
        schedule = fields
        notes.push(...more)
      }
      read = found ?? read
      rest = left
    }
  }
  const task = taskOf(rest)

  // The App and the machine: beside the schedule, or named in the task, which
  // keeps the words then.
  const app = read.app ?? APP_WORDS.find(([word]) => new RegExp(String.raw`\b(?:with|using|via)\s+${word}\b`, 'i').test(text))?.[1] ?? null
  const usable = app && (!apps || apps.includes(app))
  if (app && !usable) notes.push(`${harnessLabel(app)} is not ready on this computer.`)
  const machine = machines.find((m) => m.id === read.machine)
    ?? machines.find((m) => m.name && new RegExp(wholeName(m.name), 'i').test(text))
  if (machine && machine.status !== 'online') notes.push(`${machine.name} is not online.`)
  const online = machine?.status === 'online' ? machine.id : null

  return {
    name: named(titleFrom(task)),
    kind,
    schedule,
    notes,
    harness: usable ? app : defaults.harness ?? 'claude',
    machineId: online ?? defaults.machineId ?? machines.find((m) => m.status === 'online')?.id ?? null,
    project: read.project ?? projects.find((name) => new RegExp(wholeName(name), 'i').test(text)) ?? null,
    task,
  }
}
