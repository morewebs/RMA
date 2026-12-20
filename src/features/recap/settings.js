import { row } from '../settings-registry.js'

export const sections = [
  { id: 'recap', label: 'Week in review', group: 'preferences', phone: false, web: false },
]

export const rows = [
  row('recap-history', 'recap', 'Keep a weekly history', 'Keep counts and project folder names on this computer for 12 weeks. No prompts, commands or file contents.', ['weekly summary', 'metrics']),
  row('recap-clear', 'recap', 'Clear history', 'Remove the counts and project names already saved. Keep your preferences.', ['delete history']),
]

export const blurbs = { recap: 'Review last week’s activity in Metrics.' }
