import { row } from '../settings-registry.js'

const hint = 'Work, then rest, on repeat, until you stop.'

export const sections = [
  { id: 'focus', label: 'Focus timer', group: 'focus', phone: false, web: false },
]

export const rows = [
  row('focus-on', 'focus', 'Focus timer', hint, ['pomodoro', 'countdown']),
  row('focus-work', 'focus', 'Work length', 'Minutes in a work phase.', ['focus timer', 'duration']),
  row('focus-rest', 'focus', 'Rest length', 'Minutes in a rest phase.', ['focus timer', 'break', 'duration']),
]

export const blurbs = { focus: 'Timed work with breaks, counted down on this computer.' }
