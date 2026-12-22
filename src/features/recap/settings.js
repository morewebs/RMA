import { N_ } from '../../i18n/index.js'
import { row } from '../settings-registry.js'

export const sections = [
  { id: 'recap', label: N_('Week in review'), group: 'preferences', phone: false, web: false },
]

export const rows = [
  row('recap-history', 'recap', N_('Keep a weekly history'), N_('Keep counts and project folder names on this computer for 12 weeks. No prompts, commands or file contents.'), ['weekly summary', 'metrics']),
  row('recap-clear', 'recap', N_('Clear history'), N_('Remove the counts and project names already saved. Keep your preferences.'), ['delete history']),
]

export const blurbs = { recap: N_('Review last week’s activity in Metrics.') }
