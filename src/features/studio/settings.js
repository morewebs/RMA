import { N_ } from '../../i18n/index.js'
import { row } from '../settings-registry.js'

export const sections = [
  { id: 'studio', label: N_('Studio'), group: 'preferences', phone: false, web: false },
]

export const rows = [
  row('studio-enabled', 'studio', N_('Show the Studio'), N_('Off, the Studio draws nothing.'), ['room', 'companion']),
  row('studio-door', 'studio', N_('Go to the door for requests'), N_('Requests show under the Studio. Nothing is allowed without your click.'), ['approval', 'permission']),
  row('studio-day-night', 'studio', N_('Day and night'), N_('Darker from 8 pm to 7 am.'), ['night', 'dark']),
]

export const blurbs = { studio: N_('The room where the companion lives.') }

export const terms = { studio: ['room', 'studio'] }
